//! Status model shared by the CLI and, later, the app.
//!
//! Every result is one of three words (OK, Warning, Error) plus a message that
//! names the item, the rule and the fix (design guide, sections 6.7 and 10).

use std::fmt::Write as _;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Warning,
    Error,
}

impl Status {
    pub fn word(self) -> &'static str {
        match self {
            Status::Ok => "OK",
            Status::Warning => "Warning",
            Status::Error => "Error",
        }
    }
}

/// One checked item, for example `Keyboard` for one kernel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub status: Status,
    pub item: String,
    pub message: String,
}

impl Finding {
    pub fn new(status: Status, item: &str, message: impl Into<String>) -> Self {
        Finding {
            status,
            item: item.to_string(),
            message: message.into(),
        }
    }
    pub fn ok(item: &str, message: impl Into<String>) -> Self {
        Self::new(Status::Ok, item, message)
    }
    pub fn warning(item: &str, message: impl Into<String>) -> Self {
        Self::new(Status::Warning, item, message)
    }
    pub fn error(item: &str, message: impl Into<String>) -> Self {
        Self::new(Status::Error, item, message)
    }
}

/// All findings of one run, in the order they were checked.
#[derive(Debug, Default, Clone, Serialize)]
pub struct Report {
    pub findings: Vec<Finding>,
}

impl Report {
    pub fn push(&mut self, finding: Finding) {
        self.findings.push(finding);
    }

    pub fn extend(&mut self, findings: impl IntoIterator<Item = Finding>) {
        self.findings.extend(findings);
    }

    pub fn count(&self, status: Status) -> usize {
        self.findings.iter().filter(|f| f.status == status).count()
    }

    /// The worst status in the report; `Ok` when empty.
    pub fn worst(&self) -> Status {
        self.findings
            .iter()
            .map(|f| f.status)
            .max()
            .unwrap_or(Status::Ok)
    }

    /// Process exit code: 0 all OK, 1 warnings, 2 errors.
    pub fn exit_code(&self) -> i32 {
        match self.worst() {
            Status::Ok => 0,
            Status::Warning => 1,
            Status::Error => 2,
        }
    }

    /// Terminal output: status word first, then item and message, then a summary.
    pub fn to_text(&self, changed: bool) -> String {
        // `writeln!` into a String cannot fail, so its results are ignored.
        let mut out = String::new();
        for f in &self.findings {
            let _ = writeln!(out, "{:<8} {}: {}", f.status.word(), f.item, f.message);
        }
        let plural = |n: usize, word: &str| {
            if n == 1 {
                format!("{n} {word}")
            } else {
                format!("{n} {word}s")
            }
        };
        let _ = writeln!(
            out,
            "\n{} OK, {}, {}. {}",
            self.count(Status::Ok),
            plural(self.count(Status::Warning), "warning"),
            plural(self.count(Status::Error), "error"),
            if changed {
                "Changes were made."
            } else {
                "Nothing was changed."
            }
        );
        out
    }

    /// Machine-readable output for the app: `{"findings":[...],"ok":n,"warnings":n,"errors":n}`.
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "findings": self.findings,
            "ok": self.count(Status::Ok),
            "warnings": self.count(Status::Warning),
            "errors": self.count(Status::Error),
        })
        .to_string()
    }

    /// Add a finding and pass it to `emit` straight away, so callers can show progress.
    pub fn push_emit(&mut self, finding: Finding, emit: &mut dyn FnMut(&Finding)) {
        emit(&finding);
        self.findings.push(finding);
    }

    /// Stop before changing anything: an Error for `item` that ends with
    /// "Nothing was changed.", shown at once and kept in the report.
    pub fn refuse(
        &mut self,
        item: &str,
        why: impl std::fmt::Display,
        emit: &mut dyn FnMut(&Finding),
    ) {
        self.push_emit(
            Finding::error(item, format!("{why}. Nothing was changed.")),
            emit,
        );
    }
}

/// One progress line for a running install or uninstall: `{"type":"step",...}`.
pub fn json_step(f: &Finding) -> String {
    serde_json::json!({"type": "step", "status": f.status, "item": f.item, "message": f.message})
        .to_string()
}

/// Last line of a run: `{"type":"done","changed":bool,"ok":n,"warnings":n,"errors":n}`.
pub fn json_done(report: &Report, changed: bool) -> String {
    serde_json::json!({
        "type": "done",
        "changed": changed,
        "ok": report.count(Status::Ok),
        "warnings": report.count(Status::Warning),
        "errors": report.count(Status::Error),
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worst_and_exit_code() {
        let mut r = Report::default();
        assert_eq!(r.exit_code(), 0);
        r.push(Finding::ok("A", "fine"));
        assert_eq!(r.exit_code(), 0);
        r.push(Finding::warning("B", "hmm"));
        assert_eq!(r.exit_code(), 1);
        r.push(Finding::error("C", "bad"));
        assert_eq!(r.worst(), Status::Error);
        assert_eq!(r.exit_code(), 2);
    }

    #[test]
    fn text_output() {
        let mut r = Report::default();
        r.push(Finding::ok("Keyboard", "fine."));
        r.push(Finding::warning("Preflight", "one kernel."));
        let text = r.to_text(false);
        assert_eq!(
            text,
            "OK       Keyboard: fine.\nWarning  Preflight: one kernel.\n\n1 OK, 1 warning, 0 errors. Nothing was changed.\n"
        );
    }

    #[test]
    fn json_escapes() {
        let mut r = Report::default();
        r.push(Finding::error("K", "say \"hi\"\\\n"));
        assert_eq!(
            r.to_json(),
            r#"{"errors":1,"findings":[{"item":"K","message":"say \"hi\"\\\n","status":"error"}],"ok":0,"warnings":0}"#
        );
    }
}
