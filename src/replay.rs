//! Replays the recorded cases through a replay program and compares its answers with the recording.

use crate::types::{Value, hex, unhex};
use crate::unit::{Export, Unit, sha256};
use anyhow::{Context, Result, bail};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// What the recording says a call did.
#[derive(Clone, Debug)]
pub enum Expected {
    Ok(Value),
    /// The original threw or returned an error. `text` is what the recording has of it, if anything.
    /// `exact` says that the language's errors have no class, so the whole text has to be the same.
    Error { text: Option<String>, exact: bool },
    /// The original crashed.
    Panic,
}

/// What the replay program did with a call.
#[derive(Clone, Debug)]
pub enum Actual {
    Ok(Value),
    Error(String),
    /// The program died before it answered: a panic, a failed check or a fault.
    Crash { status: String, stderr: String },
    Timeout,
    /// The program went on without answering, or its answer could not be read.
    Unreadable(String),
}

pub struct Case {
    /// Its line in `cases.jsonl`, from 1.
    pub line: usize,
    pub function: String,
    pub request: String,
    pub expected: Expected,
    /// The call as a person would write it, for a mismatch's report.
    pub shown: String,
    pub from: Option<String>,
}

/// Lines of the recording that could not be sent, each with the reason.
pub type Unsent = Vec<(usize, String)>;

pub struct Outcome {
    pub case: Case,
    pub actual: Actual,
    pub matched: bool,
}

pub struct Report {
    pub outcomes: Vec<Outcome>,
    /// Lines of the recording that could not be sent, each with the reason. Each counts as a failure.
    pub unsent: Unsent,
    /// Recorded cases of exports that the unit leaves in the original, by export. They are not replayed,
    /// and they are no failure: the export isn't ported, and every summary says so.
    pub left_out: BTreeMap<String, usize>,
    pub restarts: usize,
}

/// A recording, read: the cases to send, the lines that can't be sent, and the cases of exports left out.
pub struct Loaded {
    pub cases: Vec<Case>,
    pub unsent: Unsent,
    pub left_out: BTreeMap<String, usize>,
}

impl Report {
    pub fn total(&self) -> usize {
        self.outcomes.len() + self.unsent.len()
    }

    pub fn matched(&self) -> usize {
        self.outcomes.iter().filter(|outcome| outcome.matched).count()
    }

    pub fn passed(&self) -> bool {
        self.total() > 0 && self.matched() == self.total()
    }
}

/// Reads the recording into cases. A line that can't be sent is kept apart, with the reason.
pub fn load_cases(unit: &Unit, recording: &str) -> Result<Loaded> {
    let mut loaded = Loaded { cases: Vec::new(), unsent: Vec::new(), left_out: BTreeMap::new() };
    for (index, text) in recording.lines().enumerate() {
        let line = index + 1;
        if text.trim().is_empty() {
            continue;
        }
        let json: Json = serde_json::from_str(text).with_context(|| format!("line {line} of the recording is not JSON"))?;
        let function = json.get("fn").and_then(Json::as_str).unwrap_or_default();
        if unit.skipped.iter().any(|skipped| skipped.name == function) {
            *loaded.left_out.entry(function.to_string()).or_default() += 1;
            continue;
        }
        match read_case(unit, line, &json) {
            Ok(case) => loaded.cases.push(case),
            Err(reason) => loaded.unsent.push((line, format!("{reason:#}"))),
        }
    }
    Ok(loaded)
}

fn read_case(unit: &Unit, line: usize, json: &Json) -> Result<Case> {
    let function = json.get("fn").and_then(Json::as_str).context("it names no function (a class scenario?)")?.to_string();
    let Some(export) = unit.export(&function) else { bail!("`{function}` is not an export of this unit") };
    let args = json.get("args").and_then(Json::as_array).context("it has no argument array")?;
    // Python and Ruby pass some arguments by keyword. Each goes to the parameter of that name.
    let empty = serde_json::Map::new();
    let kwargs = json.get("kwargs").and_then(Json::as_object).unwrap_or(&empty);
    for (index, key) in kwargs.keys().enumerate() {
        match export.params.iter().position(|param| param.name == *key) {
            Some(position) if position < args.len() => bail!("it passes `{key}` twice, by position and by keyword"),
            Some(_) => {}
            None => bail!("keyword {} names `{key}`, which is no parameter of `{function}`", index + 1),
        }
    }
    for key in ["args_after", "stdout", "output"] {
        if json.get(key).is_some() {
            bail!("it records `{key}`, which this version can't compare");
        }
    }
    let types = export.param_types()?;
    if args.len() > types.len() {
        bail!("it passes {} arguments and `{function}` takes {}", args.len(), types.len());
    }
    let mut fields = vec![line.to_string(), function.clone()];
    let mut shown = Vec::new();
    for (index, ty) in types.iter().enumerate() {
        // An argument that the call left out is an optional one that wasn't given.
        let keyword = kwargs.get(&export.params[index].name);
        let arg = args.get(index).or(keyword).unwrap_or(&Json::Null);
        let value = if unit.language == "c" { Value::from_json_as_c(arg, ty) } else { Value::from_json(arg, ty) }
            .with_context(|| format!("argument {}", index + 1))?;
        fields.push(value.encode());
        if index < args.len() {
            // A C argument may have been converted on the way in, so show what the recording has too.
            let recorded = arg.to_string();
            let passed = value.to_string();
            let converted = matches!(ty, crate::types::Ty::Int { .. }) && recorded != passed;
            shown.push(if converted { format!("{recorded} (passed as {passed})") } else { passed });
        } else if keyword.is_some() {
            shown.push(format!("{}={value}", export.params[index].name));
        }
    }
    let expected = expected(unit, export, json)?;
    Ok(Case {
        line,
        shown: format!("{function}({})", shown.join(", ")),
        function,
        request: fields.join("\t"),
        expected,
        from: json.get("from").map(describe_source),
    })
}

fn expected(unit: &Unit, export: &Export, json: &Json) -> Result<Expected> {
    if let Some(ok) = json.get("ok") {
        return Ok(Expected::Ok(Value::from_json(ok, &export.return_type()?).context("its recorded result")?));
    }
    if let Some(error) = json.get("error") {
        let text = match error {
            Json::String(text) => Some(text.clone()),
            Json::Object(map) => ["class", "name", "type"].iter().find_map(|key| map.get(*key)).and_then(Json::as_str).map(str::to_string),
            _ => None,
        };
        // Go, C and Swift errors have no class, so Rust Anything matches them on their text.
        let exact = matches!(unit.language.as_str(), "go" | "c" | "swift");
        return Ok(Expected::Error { text, exact });
    }
    if json.get("panic").is_some() {
        return Ok(Expected::Panic);
    }
    bail!("it has no recorded outcome (`ok`, `error` or `panic`)")
}

/// Where Rust Anything says a case came from, as in `inputs (extra.jsonl:3)`.
fn describe_source(from: &Json) -> String {
    let text = |key: &str| from.get(key).and_then(Json::as_str);
    match (text("source"), text("file"), from.get("line").and_then(Json::as_u64)) {
        (Some(source), Some(file), Some(line)) => format!("{source} ({file}:{line})"),
        (Some(source), Some(file), None) => format!("{source} ({file})"),
        (Some(source), None, _) => source.to_string(),
        _ => from.to_string(),
    }
}

/// An error's class: what its text has before the first colon.
fn class_of(text: &str) -> &str {
    text.split(':').next().unwrap_or_default().trim()
}

/// Runs every case through the program at `program`. When the program dies, the case that it was
/// on is marked as a crash, and a new process takes the cases after it.
pub fn run(unit: &Unit, program: &Path, loaded: Loaded, timeout: Duration) -> Result<Report> {
    let Loaded { cases, unsent, left_out } = loaded;
    let mut answers: BTreeMap<usize, Actual> = BTreeMap::new();
    let mut pending: Vec<&Case> = cases.iter().collect();
    let mut restarts = 0;
    while !pending.is_empty() {
        let batch = run_batch(program, &pending, timeout)?;
        let mut next = Vec::new();
        let mut stopped = false;
        for (position, case) in pending.iter().enumerate() {
            if let Some(line) = batch.lines.get(&case.line) {
                answers.insert(case.line, read_answer(unit, case, line));
                continue;
            }
            // The first case with no answer is the one that the program was on when it stopped.
            let actual = if batch.timed_out {
                Actual::Timeout
            } else if batch.status.success() {
                Actual::Unreadable("the program ended without answering".into())
            } else {
                Actual::Crash { status: describe(batch.status), stderr: batch.stderr.clone() }
            };
            answers.insert(case.line, actual);
            next = pending[position + 1..].to_vec();
            stopped = true;
            break;
        }
        if stopped && !next.is_empty() {
            restarts += 1;
        }
        pending = next;
    }
    let outcomes = cases
        .into_iter()
        .map(|case| {
            let actual = answers.remove(&case.line).unwrap_or(Actual::Unreadable("no answer".into()));
            let matched = matches(&case.expected, &actual);
            Outcome { case, actual, matched }
        })
        .collect();
    Ok(Report { outcomes, unsent, left_out, restarts })
}

struct Batch {
    lines: BTreeMap<usize, String>,
    status: ExitStatus,
    stderr: String,
    timed_out: bool,
}

fn run_batch(program: &Path, cases: &[&Case], timeout: Duration) -> Result<Batch> {
    let mut child = Command::new(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("could not start {}", program.display()))?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr = child.stderr.take().expect("stderr is piped");

    let input: String = cases.iter().map(|case| format!("{}\n", case.request)).collect();
    // The program may die with input unread, so a failed write is no error of ours.
    let writer = thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let (sender, receiver) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut lines = BTreeMap::new();
        for line in BufReader::new(stdout).lines().map_while(|line| line.ok()) {
            let index = line.split('\t').next().and_then(|index| index.parse::<usize>().ok());
            if let Some(index) = index {
                lines.insert(index, line);
            }
        }
        let _ = sender.send(lines);
    });
    let errors = thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    });

    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            timed_out = true;
            let _ = child.kill();
            break child.wait()?;
        }
        thread::sleep(Duration::from_millis(5));
    };
    let lines = receiver.recv_timeout(Duration::from_secs(10)).unwrap_or_default();
    let _ = writer.join();
    let _ = reader.join();
    let stderr = errors.join().unwrap_or_default();
    Ok(Batch { lines, status, stderr: tail(&stderr), timed_out })
}

fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(6)..].join("\n")
}

fn describe(status: ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            let name = match signal {
                4 => " (SIGILL, how a Rattle panic ends)",
                5 => " (SIGTRAP, how a Rattle stack overflow ends)",
                6 => " (SIGABRT)",
                8 => " (SIGFPE)",
                9 => " (SIGKILL)",
                11 => " (SIGSEGV)",
                _ => "",
            };
            return format!("signal {signal}{name}");
        }
    }
    match status.code() {
        Some(code) => format!("exit status {code}"),
        None => "an unknown status".into(),
    }
}

fn read_answer(unit: &Unit, case: &Case, line: &str) -> Actual {
    let fields: Vec<&str> = line.split('\t').collect();
    let export = unit.export(&case.function).expect("a sent case names an export");
    match fields.as_slice() {
        [_, "ok", value] => match export.return_type().and_then(|ty| Value::decode(value, &ty)) {
            Ok(value) => Actual::Ok(value),
            Err(error) => Actual::Unreadable(format!("{error:#}")),
        },
        [_, "err", message] => match unhex(message) {
            Ok(bytes) => Actual::Error(String::from_utf8_lossy(&bytes).into_owned()),
            Err(error) => Actual::Unreadable(format!("{error:#}")),
        },
        [_, "bad"] => Actual::Unreadable("the replay program could not read the case".into()),
        _ => Actual::Unreadable(format!("an answer of another shape: {line:?}")),
    }
}

fn matches(expected: &Expected, actual: &Actual) -> bool {
    match (expected, actual) {
        (Expected::Ok(want), Actual::Ok(got)) => want.matches(got),
        (Expected::Error { text: Some(want), exact: true }, Actual::Error(got)) => want == got,
        // An error matches on its class, which the port writes before a colon.
        (Expected::Error { text: Some(want), exact: false }, Actual::Error(got)) => class_of(want) == class_of(got),
        (Expected::Error { text: None, .. }, Actual::Error(_)) => true,
        (Expected::Panic, Actual::Crash { .. }) => true,
        _ => false,
    }
}

impl std::fmt::Display for Expected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Expected::Ok(value) => write!(f, "{value}"),
            Expected::Error { text: Some(text), exact: true } => write!(f, "the error {text:?}"),
            Expected::Error { text: Some(text), exact: false } => write!(f, "an error of class {}", class_of(text)),
            Expected::Error { text: None, .. } => write!(f, "an error"),
            Expected::Panic => write!(f, "a crash"),
        }
    }
}

impl std::fmt::Display for Actual {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Actual::Ok(value) => write!(f, "{value}"),
            Actual::Error(message) => write!(f, "the error {message:?}"),
            Actual::Crash { status, stderr } if stderr.is_empty() => write!(f, "a crash: {status}"),
            Actual::Crash { status, stderr } => write!(f, "a crash: {status}\n    {}", stderr.replace('\n', "\n    ")),
            Actual::Timeout => write!(f, "no answer in time"),
            Actual::Unreadable(why) => write!(f, "no answer that can be read: {why}"),
        }
    }
}

/// Replays another recording of the same unit, such as one that a reviewer made after the port was
/// written. It isn't the pinned recording, so its hash goes into the report in place of a pin.
pub fn extra(unit: &Unit, program: &Path, path: &Path, build: &str, timeout: Duration, show_all: bool) -> Result<(Json, bool)> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading the extra recording {}", path.display()))?;
    let loaded = load_cases(unit, &text)?;
    println!("\nAlso replaying {} cases of {}", loaded.cases.len(), path.display());
    let report = run(unit, program, loaded, timeout)?;
    let mut summary = print(unit, &report, program, build, show_all)?;
    summary["recording"] = json!(path.display().to_string());
    summary["recording_sha256"] = json!(sha256(text.as_bytes()));
    // An empty extra recording checks nothing, so it can't count as a pass.
    Ok((summary, report.passed() && report.total() > 0))
}

/// Prints the report, and returns what `last-replay.json` keeps of it.
pub fn print(unit: &Unit, report: &Report, program: &Path, build: &str, show_all: bool) -> Result<Json> {
    let mut per_function: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for outcome in &report.outcomes {
        let entry = per_function.entry(outcome.case.function.as_str()).or_default();
        entry.1 += 1;
        if outcome.matched {
            entry.0 += 1;
        }
    }
    println!("{}/{} cases match", report.matched(), report.total());
    for export in &unit.exports {
        match per_function.get(export.name.as_str()) {
            Some((matched, total)) => println!("  {}: {matched}/{total}", export.name),
            None => println!("  {}: no recorded case", export.name),
        }
    }
    for skipped in &unit.skipped {
        let cases = report.left_out.get(&skipped.name).copied().unwrap_or(0);
        println!("  {} is not ported, and its {cases} recorded cases were not replayed: {}", skipped.name, skipped.reason);
    }
    if report.restarts > 0 {
        println!("The replay program died and was started again {} time(s).", report.restarts);
    }
    let failures: Vec<&Outcome> = report.outcomes.iter().filter(|outcome| !outcome.matched).collect();
    let limit = if show_all { usize::MAX } else { 20 };
    for outcome in failures.iter().take(limit) {
        println!("- {}: expected {}, got {}", outcome.case.shown, outcome.case.expected, outcome.actual);
        match &outcome.case.from {
            Some(from) => println!("  line {} of the recording, from {from}", outcome.case.line),
            None => println!("  line {} of the recording", outcome.case.line),
        }
    }
    if failures.len() > limit {
        println!("  .. and {} more (`--all` lists them)", failures.len() - limit);
    }
    for (line, reason) in report.unsent.iter().take(limit) {
        println!("- line {line} of the recording was not replayed: {reason}");
    }
    if report.unsent.len() > limit {
        println!("  .. and {} more lines that were not replayed", report.unsent.len() - limit);
    }
    if report.total() == 0 {
        println!("The recording holds no case, so nothing was checked.");
    }
    let program_bytes = std::fs::read(program).unwrap_or_default();
    Ok(json!({
        "schema": "rattle-anything/replay@1",
        "build": build,
        "program": program.display().to_string(),
        "program_sha256": sha256(&program_bytes),
        "recording_sha256": unit.recording.sha256,
        "total": report.total(),
        "matched": report.matched(),
        "not_replayed": report.unsent.len(),
        "left_in_the_original": unit.skipped.iter().map(|skipped| json!({
            "export": skipped.name,
            "reason": skipped.reason,
            "cases": report.left_out.get(&skipped.name).copied().unwrap_or(0),
        })).collect::<Vec<_>>(),
        "restarts": report.restarts,
        "passed": report.passed(),
        "first_mismatches": failures.iter().take(20).map(|outcome| json!({
            "line": outcome.case.line,
            "call": outcome.case.shown,
            "request": hex(outcome.case.request.as_bytes()),
            "expected": outcome.case.expected.to_string(),
            "got": outcome.actual.to_string(),
        })).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::{Export, Param, Recording, SCHEMA};

    fn unit() -> Unit {
        Unit {
            schema: SCHEMA.into(),
            name: "demo".into(),
            language: "ts".into(),
            original: "demo.ts".into(),
            port_crate: "demo_port".into(),
            replay_crate: "demo_replay".into(),
            recording: Recording { cases: "recording/cases.jsonl".into(), lines: 0, sha256: String::new() },
            exports: vec![Export {
                name: "hasAt".into(),
                params: vec![Param { name: "text".into(), ty: "str".into() }, Param { name: "from".into(), ty: "opt<i64>".into() }],
                returns: "bool".into(),
                fallible: true,
                prototype: None,
                origin: None,
            }],
            skipped: vec![],
        }
    }

    #[test]
    fn a_case_becomes_one_line() {
        let recording = "{\"fn\": \"hasAt\", \"args\": [\"a@b\"], \"ok\": true}\n\
                         {\"fn\": \"hasAt\", \"args\": [\"x\", 3], \"error\": \"RangeError: no\"}\n\
                         {\"fn\": \"other\", \"args\": [], \"ok\": 1}\n";
        let loaded = load_cases(&unit(), recording).unwrap();
        assert_eq!(loaded.cases.len(), 2);
        assert_eq!(loaded.cases[0].request, "1\thasAt\t614062\t~");
        assert_eq!(loaded.cases[1].request, "2\thasAt\t78\t=3");
        assert_eq!(loaded.cases[0].shown, "hasAt(\"a@b\")");
        assert_eq!(loaded.unsent.len(), 1);
        assert_eq!(loaded.unsent[0].0, 3);
    }

    #[test]
    fn keywords_go_to_their_parameters() {
        let recording = "{\"fn\": \"hasAt\", \"args\": [\"x\"], \"kwargs\": {\"from\": 7}, \"ok\": true}\n\
                         {\"fn\": \"hasAt\", \"args\": [\"x\"], \"kwargs\": {}, \"ok\": true}\n\
                         {\"fn\": \"hasAt\", \"args\": [\"x\", 1], \"kwargs\": {\"from\": 7}, \"ok\": true}\n\
                         {\"fn\": \"hasAt\", \"args\": [\"x\"], \"kwargs\": {\"upto\": 7}, \"ok\": true}\n";
        let loaded = load_cases(&unit(), recording).unwrap();
        assert_eq!(loaded.cases.len(), 2);
        assert_eq!(loaded.cases[0].request, "1\thasAt\t78\t=7");
        assert_eq!(loaded.cases[0].shown, "hasAt(\"x\", from=7)");
        assert_eq!(loaded.cases[1].request, "2\thasAt\t78\t~");
        assert_eq!(loaded.unsent.len(), 2, "a keyword given twice, and one that names no parameter");
    }

    #[test]
    fn an_export_left_in_the_original_is_counted_apart() {
        let mut unit = unit();
        unit.skipped.push(crate::unit::Skipped { name: "other".into(), reason: "kept in the original: needs Unicode tables".into() });
        let recording = "{\"fn\": \"hasAt\", \"args\": [\"a\"], \"ok\": true}\n{\"fn\": \"other\", \"args\": [], \"ok\": 1}\n";
        let loaded = load_cases(&unit, recording).unwrap();
        assert_eq!(loaded.cases.len(), 1);
        assert!(loaded.unsent.is_empty());
        assert_eq!(loaded.left_out.get("other"), Some(&1));
    }

    #[test]
    fn errors_match_on_their_class() {
        let want = Expected::Error { text: Some("ValueError: size must be positive".into()), exact: false };
        assert!(matches(&want, &Actual::Error("ValueError: other words".into())));
        assert!(matches(&want, &Actual::Error("ValueError".into())));
        assert!(!matches(&want, &Actual::Error("ValueErrors: no".into())));
        assert!(!matches(&want, &Actual::Ok(Value::Bool(true))));
        let exact = Expected::Error { text: Some("not a number".into()), exact: true };
        assert!(matches(&exact, &Actual::Error("not a number".into())));
        assert!(!matches(&exact, &Actual::Error("not a number: x".into())));
        assert!(!matches(&Expected::Ok(Value::Bool(true)), &Actual::Crash { status: String::new(), stderr: String::new() }));
    }
}
