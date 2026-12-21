//! App side of `stage_timer`: the parts that need the window, the app state or
//! app-only modules. The engine part is `dudel_core::stage_timer`, re-exported
//! here so `crate::stage_timer::…` paths keep working.
pub(crate) use dudel_core::stage_timer::*;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

impl crate::Dudel {
    /// This frame's record; resets the stage timers.
    pub(crate) fn stage_frame(&self, t_ms: f64, interval_ms: f64, frame_ms: f64) -> Frame {
        let (mut stages, mut calls) = (
            std::collections::BTreeMap::new(),
            std::collections::BTreeMap::new(),
        );
        for (name, (ms, count)) in NAMES.iter().zip(take()) {
            if count > 0 {
                stages.insert(*name, (ms * 1000.0).round() / 1000.0);
                calls.insert(*name, count);
            }
        }
        Frame {
            t_ms,
            interval_ms,
            frame_ms,
            stroking: self.stroking,
            dabs: self.performance.dabs,
            queued: self.render_queue.queued_dabs(usize::MAX),
            composite_ms: self.performance.composite_ms,
            upload_ms: self.performance.upload_ms,
            display_worker_ms: self.performance.display_worker_ms,
            stages,
            calls,
        }
    }
}

/// What a traced stroke was painted with and on: the line before its first
/// frame. Without it a trace cannot tell a wet brush from a plain one that
/// was meant to be wet.
#[derive(serde::Serialize)]
struct Setup<'a> {
    tool: &'static str,
    brush: &'a str,
    mode: &'static str,
    size_px: f32,
    aspect: f32,
    angle: f32,
    spacing: f32,
    hardness: f32,
    opacity: f32,
    flow: f32,
    water: f32,
    pigment: f32,
    granulation: f32,
    paper_response: f32,
    pressure_size: bool,
    pressure_opacity: bool,
    canvas: [usize; 2],
    paper: bool,
    /// The active layer's material, or "Plain".
    layer: &'static str,
    zoom: f32,
}

impl crate::Dudel {
    fn stroke_setup(&self) -> Setup<'_> {
        let brush = &self.brush;
        Setup {
            tool: self.tool.name(),
            brush: &brush.name,
            mode: brush.blend.name(),
            size_px: brush.size,
            aspect: brush.aspect,
            angle: brush.angle,
            spacing: brush.spacing,
            hardness: brush.hardness,
            opacity: brush.opacity,
            flow: brush.flow,
            water: brush.wetness,
            pigment: brush.pigment,
            granulation: brush.granulation,
            paper_response: brush.paper_response,
            pressure_size: brush.pressure_size,
            pressure_opacity: brush.pressure_opacity,
            canvas: [self.doc.width, self.doc.height],
            paper: self.doc.paper.is_some(),
            layer: self
                .doc
                .layers
                .get(self.doc.active)
                .and_then(|layer| layer.material.as_ref())
                .map_or("Plain", |material| material.settings.kind.name()),
            zoom: self.zoom,
        }
    }
}

/// The trace file of a normal session (`DUDEL_TRACE_STROKE`), or of a lag
/// recording started from Help > Report lag.
struct Live {
    writer: std::io::BufWriter<std::fs::File>,
    began: Instant,
    previous: Instant,
    /// The last frame written had work, so the next idle frame flushes.
    active: bool,
    tally: Tally,
}

/// Frames that take longer than this, mid-stroke, count as slow.
pub(crate) const SLOW_MS: f64 = 25.0;

/// What a recording has seen so far.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Tally {
    pub strokes: usize,
    pub frames: usize,
    /// Frames after a stroke's first that came more than `SLOW_MS` after
    /// the one before.
    pub slow: usize,
    pub worst_ms: f64,
}

static LIVE: std::sync::Mutex<Option<Live>> = std::sync::Mutex::new(None);

/// Tests that start a trace take this first: there is one trace at a time.
#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Start tracing to the file named by `DUDEL_TRACE_STROKE`, if it is set.
pub(crate) fn start_live_from_env() {
    let Some(path) = std::env::var_os("DUDEL_TRACE_STROKE").filter(|p| !p.is_empty()) else {
        return;
    };
    if let Err(error) = start_live(std::path::Path::new(&path)) {
        eprintln!("DUDEL_TRACE_STROKE: {error}");
    }
}

fn start_live(path: &std::path::Path) -> std::io::Result<()> {
    let file = std::fs::File::create(path)?;
    let now = Instant::now();
    *LIVE.lock().unwrap() = Some(Live {
        writer: std::io::BufWriter::new(file),
        began: now,
        previous: now,
        active: false,
        tally: Tally::default(),
    });
    enable();
    Ok(())
}

/// Start a lag recording into `path`, its first line `header`. Refused
/// while another trace is running.
pub(crate) fn start_recording(
    path: &std::path::Path,
    header: &serde_json::Value,
) -> Result<(), String> {
    if LIVE.lock().unwrap().is_some() {
        return Err("A stroke trace is already running".into());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    start_live(path).map_err(|e| e.to_string())?;
    let mut guard = LIVE.lock().unwrap();
    let live = guard.as_mut().unwrap();
    use std::io::Write;
    serde_json::to_writer(&mut live.writer, header).map_err(|e| e.to_string())?;
    live.writer.write_all(b"\n").map_err(|e| e.to_string())?;
    live.writer.flush().map_err(|e| e.to_string())
}

/// What the running recording has seen, if one is running.
pub(crate) fn recording_tally() -> Option<Tally> {
    LIVE.lock().unwrap().as_ref().map(|live| live.tally)
}

/// End the running recording; the file is complete. Returns its tally.
pub(crate) fn stop_recording() -> Option<Tally> {
    let mut live = LIVE.lock().unwrap().take()?;
    disable();
    use std::io::Write;
    let _ = live.writer.flush();
    Some(live.tally)
}

impl crate::Dudel {
    /// End of a frame in a traced session: one JSON line per frame that
    /// painted or still has dabs waiting, and before a stroke's first frame
    /// a line with its `Setup` under "stroke".
    pub(crate) fn trace_live_frame(&self, frame_start: Instant) {
        if !ON.load(Relaxed) {
            return;
        }
        let mut guard = LIVE.lock().unwrap();
        let Some(live) = guard.as_mut() else {
            return;
        };
        use std::io::Write;
        let interval = frame_start.duration_since(live.previous).as_secs_f64() * 1000.0;
        live.previous = frame_start;
        let frame = self.stage_frame(
            frame_start.duration_since(live.began).as_secs_f64() * 1000.0,
            interval,
            self.performance.frame_ms,
        );
        if frame.stroking || frame.dabs > 0 || frame.queued > 0 {
            if !live.active {
                let setup = serde_json::json!({ "stroke": self.stroke_setup() });
                if serde_json::to_writer(&mut live.writer, &setup).is_ok() {
                    let _ = live.writer.write_all(b"\n");
                }
                live.tally.strokes += 1;
            } else if interval > SLOW_MS {
                live.tally.slow += 1;
            }
            live.tally.frames += 1;
            if live.active {
                live.tally.worst_ms = live.tally.worst_ms.max(interval);
            }
            if serde_json::to_writer(&mut live.writer, &frame).is_ok() {
                let _ = live.writer.write_all(b"\n");
            }
            live.active = true;
        } else if std::mem::take(&mut live.active) {
            // The stroke is over: the file is complete up to here even if
            // the session ends badly.
            let _ = live.writer.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::time::Instant;

    #[test]
    fn a_traced_session_writes_the_setup_then_a_line_per_stroke_frame_and_none_when_idle() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("trace.jsonl");
        start_live(&path).unwrap();
        let mut app = crate::Dudel::default();
        let start = Instant::now();
        // Idle: nothing is written.
        app.trace_live_frame(start);
        app.stroking = true;
        app.performance.dabs = 3;
        app.performance.frame_ms = 4.5;
        drop(scope(Stage::Blend));
        app.trace_live_frame(start + std::time::Duration::from_millis(16));
        // The stroke is over: the idle frame flushes and adds no line.
        app.stroking = false;
        app.performance.dabs = 0;
        app.trace_live_frame(start + std::time::Duration::from_millis(32));
        *LIVE.lock().unwrap() = None;
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        let setup: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(setup["stroke"]["mode"], "Paint");
        assert_eq!(setup["stroke"]["canvas"][0], app.doc.width);
        assert_eq!(setup["stroke"]["size_px"], f64::from(app.brush.size));
        assert_eq!(setup["stroke"]["layer"], "Plain");
        let frame: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(frame["dabs"], 3);
        assert_eq!(frame["stroking"], true);
        assert_eq!(frame["frame_ms"], 4.5);
        assert!((frame["interval_ms"].as_f64().unwrap() - 16.0).abs() < 1e-6);
        // Other tests may paint while tracing is on.
        assert!(frame["calls"]["blend"].as_u64().unwrap() >= 1);
    }
}
