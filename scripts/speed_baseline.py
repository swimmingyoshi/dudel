"""Record how fast Dudel paints and dries, and compare two recordings.

    python scripts/speed_baseline.py record                     # writes benchmarks/speed-baseline.json
    python scripts/speed_baseline.py record artifacts/new.json  # or any other file
    python scripts/speed_baseline.py compare benchmarks/speed-baseline.json artifacts/new.json

`record` builds the engine's tests in release mode, then repeats the ignored
`painting_cost` and `drying_cost` measurements (crates/dudel-core/src/material.rs),
each time in a new process. Close other programs first: another compiler running
is enough to make the numbers worthless. It takes about a minute after building.
This is a developer check and not part of CI, whose machines are shared.

The file holds the median and the spread of each case. The spread is the width of
the middle half of the repeats, so one interrupted repeat does not matter.
`compare` calls a case slower or faster only when its median moved by more than
both spreads added together and by at least 5%. Only compare recordings made on
the same computer.
"""
import argparse
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess
import sys
import tomllib

REPOSITORY = Path(__file__).resolve().parents[1]
BASELINE = REPOSITORY / "benchmarks" / "speed-baseline.json"
DEFAULT_REPEATS = 7
MEASUREMENTS = ("material::look::drying_cost", "material::look::painting_cost")
# What the measurements are built from; a change elsewhere cannot affect them.
SOURCES = ("crates/dudel-core", "Cargo.toml", "Cargo.lock", ".cargo")
# Smaller changes than this are not worth a report, however steady the repeats.
SMALLEST_CHANGE = 0.05
# A middle half wider than this share of the median means something else was running.
BUSY_SPREAD = 0.15


def cpu_name():
    name = ""
    if sys.platform == "win32":
        import winreg
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0") as key:
            name = winreg.QueryValueEx(key, "ProcessorNameString")[0]
    elif Path("/proc/cpuinfo").is_file():
        for line in Path("/proc/cpuinfo").read_text(encoding="utf-8", errors="replace").splitlines():
            if line.startswith("model name"):
                name = line.split(":", 1)[1]
                break
    return " ".join((name or platform.machine() or "unknown").split())


def git(*arguments):
    """Git's answer, or None outside a checkout (a release's source archive)."""
    try:
        return subprocess.run(["git", *arguments], cwd=REPOSITORY, check=True, stdout=subprocess.PIPE,
                              stderr=subprocess.DEVNULL, text=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def build(jobs):
    """Build the engine's tests and return the program that runs them."""
    command = ["cargo", "test", "--locked", "--release", "-p", "dudel-core", "--lib", "--no-run",
               "--message-format", "json-render-diagnostics"]
    if jobs:
        command += ["--jobs", str(jobs)]
    done = subprocess.run(command, cwd=REPOSITORY, stdout=subprocess.PIPE, text=True, encoding="utf-8")
    if done.returncode:
        raise SystemExit("The build failed; nothing was recorded.")
    for line in done.stdout.splitlines():
        message = json.loads(line)
        if message.get("executable") and message["target"]["name"] == "dudel_core":
            return message["executable"]
    raise SystemExit("Cargo did not name the test program it built.")


def timings(output):
    """{case: milliseconds} from the `speed` lines one repeat printed."""
    found = {}
    for line in output.splitlines():
        if line.startswith("speed\t"):
            _, case, ms = line.split("\t")
            found[case] = float(ms)
    return found


def measure(program):
    done = subprocess.run([program, "--ignored", "--exact", "--nocapture", "--test-threads=1", *MEASUREMENTS],
                          cwd=REPOSITORY, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          text=True, encoding="utf-8", errors="replace")
    found = timings(done.stderr)
    for kind in ("drying/", "painting/"):
        if done.returncode or not any(case.startswith(kind) for case in found):
            raise SystemExit(f"The measurements failed; nothing was recorded.\n{done.stdout}{done.stderr}")
    return found


def summary(repeats):
    """Median and spread per case; `repeats` holds one {case: ms} per repeat."""
    if len({frozenset(repeat) for repeat in repeats}) != 1:
        raise ValueError("The repeats did not measure the same cases")
    cases = {}
    for case in sorted(repeats[0]):
        values = [repeat[case] for repeat in repeats]
        low, _, high = statistics.quantiles(values, n=4, method="inclusive")
        cases[case] = {"median_ms": round(statistics.median(values), 3), "spread_ms": round(high - low, 3)}
    return cases


def record(output, repeats, jobs):
    program = build(jobs)
    found = []
    for index in range(repeats):
        print(f"Repeat {index + 1} of {repeats}", flush=True)
        found.append(measure(program))
    with (REPOSITORY / "Cargo.toml").open("rb") as stream:
        version = tomllib.load(stream)["workspace"]["package"]["version"]
    # No user, computer or folder names: this file is published.
    result = {
        "cases": summary(found),
        "commit": git("rev-parse", "HEAD") or "unknown",
        "cpu": cpu_name(),
        "dudel_version": version,
        "repeats": repeats,
        "source_changed_since_commit": bool(git("status", "--porcelain", "--", *SOURCES)),
        "threads": os.cpu_count(),
    }
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(result, indent=2, sort_keys=True) + "\n", encoding="utf-8", newline="\n")
    print(f"Wrote {len(result['cases'])} cases to {output}")
    unsteady = [case for case, timing in result["cases"].items()
                if timing["spread_ms"] > BUSY_SPREAD * timing["median_ms"]]
    if unsteady:
        print(f"WARNING: {len(unsteady)} cases varied by more than {BUSY_SPREAD:.0%} between repeats. "
              "Something else was probably running; record again on a quiet computer.")
        for case in unsteady:
            print(f"  {case}")


def verdict(old, new):
    """How one case moved: "slower", "faster" or "same"."""
    change = new["median_ms"] - old["median_ms"]
    noise = max(old["spread_ms"] + new["spread_ms"], SMALLEST_CHANGE * old["median_ms"])
    if abs(change) <= noise:
        return "same"
    return "slower" if change > 0 else "faster"


def compare(old, new):
    """The comparison of two recordings, as lines of text."""
    lines = []
    if (old["cpu"], old["threads"]) != (new["cpu"], new["threads"]):
        lines += ["WARNING: these recordings come from different processors, so the differences below",
                  "say nothing about Dudel. Record both versions on one computer.",
                  f"  old: {old['cpu']}, {old['threads']} threads",
                  f"  new: {new['cpu']}, {new['threads']} threads", ""]
    for label, side in (("old", old), ("new", new)):
        changed = ", with uncommitted source changes" if side["source_changed_since_commit"] else ""
        lines.append(f"{label}: Dudel {side['dudel_version']} at {side['commit'][:10]}{changed}")
    before, after = old["cases"], new["cases"]
    shared = sorted(before.keys() & after.keys())
    groups = {"slower": [], "faster": [], "same": []}
    for case in shared:
        groups[verdict(before[case], after[case])].append(case)

    for name in ("slower", "faster"):
        lines += ["", f"{name.capitalize()}: {len(groups[name])}"]
        for case in groups[name]:
            was, now = before[case], after[case]
            percent = f" ({now['median_ms'] / was['median_ms'] - 1:+.0%})" if was["median_ms"] else ""
            lines.append(f"  {case}: {was['median_ms']:.3f} to {now['median_ms']:.3f} ms{percent}, "
                         f"noise {was['spread_ms'] + now['spread_ms']:.3f} ms")
    lines += ["", f"Within the noise: {len(groups['same'])}"]
    for title, cases in (("Only in the old recording", before.keys() - after.keys()),
                         ("Only in the new recording", after.keys() - before.keys())):
        if cases:
            lines += ["", f"{title}:"] + [f"  {case}" for case in sorted(cases)]
    return lines


def at_least_four(text):
    value = int(text)
    if value < 4:
        raise argparse.ArgumentTypeError("a spread needs at least 4 repeats")
    return value


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    recording = commands.add_parser("record", help="measure this checkout and write a JSON file")
    recording.add_argument("output", nargs="?", type=Path, default=BASELINE)
    recording.add_argument("--repeats", type=at_least_four, default=DEFAULT_REPEATS)
    recording.add_argument("--jobs", type=int, help="limit how many compilers build at once")
    comparing = commands.add_parser("compare", help="print which cases got slower or faster")
    comparing.add_argument("old", type=Path)
    comparing.add_argument("new", type=Path)
    options = parser.parse_args()
    if options.command == "record":
        record(options.output, options.repeats, options.jobs)
    else:
        print("\n".join(compare(*(json.loads(path.read_text(encoding="utf-8")) for path in (options.old, options.new)))))


if __name__ == "__main__":
    main()
