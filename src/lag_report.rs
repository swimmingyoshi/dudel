//! Help > Report lag: record the strokes that lag, then attach the file to
//! a problem report.
//!
//! A recording is the stroke trace of `stage_timer` written to a file in the
//! problem reports folder: a first line describing the computer and the
//! document, then each stroke's brush settings and one line of timings per
//! frame it painted. No artwork and no pen positions are written. Nothing
//! is sent anywhere; the artist attaches the file themselves.
use crate::{Dudel, egui, stage_timer};
use std::path::PathBuf;

/// Recordings kept in the problem reports folder.
const KEEP: usize = 10;
const PREFIX: &str = "dudel-lag-";

#[derive(Default)]
pub(crate) struct LagReport {
    pub open: bool,
    /// The file being written.
    recording: Option<PathBuf>,
    /// The last finished recording and what it saw.
    done: Option<(PathBuf, stage_timer::Tally)>,
    error: Option<String>,
}

impl LagReport {
    pub(crate) fn recording(&self) -> bool {
        self.recording.is_some()
    }
    /// The window after a recording, for screenshots.
    pub(crate) fn capture_fixture(&mut self) {
        self.open = true;
        self.done = Some((
            PathBuf::from("dudel-lag-capture.jsonl"),
            stage_timer::Tally {
                strokes: 6,
                frames: 412,
                slow: 9,
                worst_ms: 61.0,
            },
        ));
    }
}

/// One line for a tally: "3 strokes, 412 frames, 9 slow (worst 61 ms)".
pub(crate) fn describe(tally: &stage_timer::Tally) -> String {
    let plural = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    let mut text = format!(
        "{}, {}",
        plural(tally.strokes, "stroke"),
        plural(tally.frames, "frame")
    );
    if tally.slow > 0 {
        text += &format!(
            ", {} slower than {} ms (worst {:.0} ms)",
            tally.slow,
            stage_timer::SLOW_MS,
            tally.worst_ms
        );
    } else if tally.frames > 0 {
        text += ", none slow";
    }
    text
}

fn trim(folder: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut recordings: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(PREFIX) && n.ends_with(".jsonl"))
        })
        .collect();
    recordings.sort();
    let excess = recordings.len().saturating_sub(KEEP);
    for old in &recordings[..excess] {
        let _ = std::fs::remove_file(old);
    }
}

impl Dudel {
    /// The computer and the document, for the first line of a recording.
    fn lag_header(&self) -> serde_json::Value {
        serde_json::json!({
            "lag_report": 1,
            "version": env!("CARGO_PKG_VERSION"),
            "platform": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            "threads": std::thread::available_parallelism().map_or(0, |n| n.get()),
            "native_pen": self.input.native_requested,
            "canvas": [self.doc.width, self.doc.height],
            "layers": self.doc.layers.len(),
            "paper": self.doc.paper.is_some(),
            "animation": self.doc.animation.is_some(),
            "zoom": self.zoom,
        })
    }

    pub(crate) fn start_lag_recording(&mut self) {
        let Some(folder) = crate::crash_report::folder() else {
            self.lag_report.error = Some("No folder for problem reports on this computer".into());
            return;
        };
        self.start_lag_recording_in(&folder);
    }

    pub(crate) fn start_lag_recording_in(&mut self, folder: &std::path::Path) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let path = folder.join(format!("{PREFIX}{stamp}.jsonl"));
        match stage_timer::start_recording(&path, &self.lag_header()) {
            Ok(()) => {
                trim(folder);
                self.lag_report.recording = Some(path);
                self.lag_report.done = None;
                self.lag_report.error = None;
                self.status = "Recording lag: paint the strokes that lag, then Stop".into();
            }
            Err(error) => self.lag_report.error = Some(error),
        }
    }

    pub(crate) fn stop_lag_recording(&mut self) {
        let Some(path) = self.lag_report.recording.take() else {
            return;
        };
        let tally = stage_timer::stop_recording().unwrap_or_default();
        self.status = format!("Lag recording saved: {}", describe(&tally));
        self.lag_report.done = Some((path, tally));
    }

    pub(crate) fn lag_report_window(&mut self, ctx: &egui::Context) {
        if !self.lag_report.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Report lag")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                ui.label(
                    "If strokes lag behind the pen, record a few of them and attach the \
                     file to a problem report.",
                );
                ui.label(
                    egui::RichText::new(
                        "The file holds timings, brush settings and the canvas size: no \
                         artwork and no pen positions. Nothing is sent; you attach it yourself.",
                    )
                    .small()
                    .weak(),
                );
                ui.add_space(6.0);
                if self.lag_report.recording() {
                    let tally = stage_timer::recording_tally().unwrap_or_default();
                    ui.label(format!("Recording… {}", describe(&tally)));
                    ui.label("Paint the strokes that lag, then stop.");
                    if ui.button("Stop and save").clicked() {
                        self.stop_lag_recording();
                    }
                    ctx.request_repaint_after(std::time::Duration::from_millis(250));
                } else if ui.button("Start recording").clicked() {
                    self.start_lag_recording();
                }
                if let Some(error) = &self.lag_report.error {
                    ui.colored_label(ui.visuals().warn_fg_color, error);
                }
                if let Some((path, tally)) = self.lag_report.done.clone() {
                    ui.separator();
                    ui.label(format!("Saved: {}", describe(&tally)));
                    ui.horizontal(|ui| {
                        if ui.button("Show the file").clicked()
                            && let Err(error) = crate::locations::reveal(&path)
                        {
                            self.status = error;
                        }
                        if ui.button("Report on GitHub…").clicked() {
                            ui.ctx()
                                .open_url(egui::OpenUrl::new_tab(crate::crash_report::ISSUES));
                        }
                    });
                    ui.label(
                        egui::RichText::new(
                            "Say which pen or tablet you use and what the brush felt like.",
                        )
                        .small()
                        .weak(),
                    );
                }
            });
        if !open {
            self.lag_report.open = false;
            // Closing the window ends a recording, so nothing records unseen.
            self.stop_lag_recording();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_writes_a_header_then_strokes_and_counts_slow_frames() {
        let _lock = stage_timer::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let folder = tempfile::tempdir().unwrap();
        let mut app = Dudel::default();
        app.start_lag_recording_in(folder.path());
        assert!(app.lag_report.recording(), "{:?}", app.lag_report.error);
        // A second trace can't start while this one runs.
        assert!(
            stage_timer::start_recording(&folder.path().join("other.jsonl"), &Default::default())
                .is_err()
        );
        let start = std::time::Instant::now();
        let ms = std::time::Duration::from_millis;
        app.stroking = true;
        app.performance.dabs = 2;
        // The first frame of a stroke never counts as slow.
        app.trace_live_frame(start + ms(500));
        app.trace_live_frame(start + ms(516));
        app.trace_live_frame(start + ms(576));
        app.stroking = false;
        app.performance.dabs = 0;
        app.trace_live_frame(start + ms(592));
        app.stop_lag_recording();
        let (path, tally) = app.lag_report.done.clone().unwrap();
        assert_eq!(tally.strokes, 1);
        assert_eq!(tally.frames, 3);
        assert_eq!(tally.slow, 1);
        assert!((tally.worst_ms - 60.0).abs() < 1.0, "{tally:?}");
        assert_eq!(
            describe(&tally),
            "1 stroke, 3 frames, 1 slower than 25 ms (worst 60 ms)"
        );
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<serde_json::Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 5, "{text}");
        assert_eq!(lines[0]["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(lines[0]["canvas"][0], app.doc.width);
        assert!(lines[1]["stroke"]["brush"].is_string());
        assert_eq!(lines[2]["dabs"], 2);
        // Stopped: tracing is off and a new recording may start.
        assert!(stage_timer::recording_tally().is_none());
        assert!(!stage_timer::ON.load(std::sync::atomic::Ordering::Relaxed));
    }

    #[test]
    fn old_recordings_are_trimmed() {
        let folder = tempfile::tempdir().unwrap();
        for n in 0..KEEP + 3 {
            std::fs::write(folder.path().join(format!("{PREFIX}{n:04}.jsonl")), "").unwrap();
        }
        std::fs::write(folder.path().join("dudel-problem-1.txt"), "").unwrap();
        trim(folder.path());
        let left: Vec<_> = std::fs::read_dir(folder.path())
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(left.len(), KEEP + 1, "problem reports are not touched");
        assert!(!folder.path().join(format!("{PREFIX}0000.jsonl")).exists());
    }
}
