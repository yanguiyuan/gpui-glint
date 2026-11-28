use std::io::Write;
use std::process::{Command, Stdio};

/// Whether `language` has a formatter available to the editor.
pub(super) fn supported(language: &str) -> bool {
    matches!(
        language.to_ascii_lowercase().as_str(),
        "json" | "rust" | "rs" | "go"
    )
}

/// Format `text`; `None` when the formatter is missing or rejects the source.
pub(super) fn format(language: &str, text: &str) -> Option<String> {
    match language.to_ascii_lowercase().as_str() {
        "json" => {
            let value = serde_json::from_str::<serde_json::Value>(text).ok()?;
            serde_json::to_string_pretty(&value).ok()
        }
        "rust" | "rs" => pipe(
            Command::new("rustfmt").args(["--edition", "2024", "--emit", "stdout"]),
            text,
        ),
        "go" => pipe(&mut Command::new("gofmt"), text),
        _ => None,
    }
}

fn pipe(command: &mut Command, text: &str) -> Option<String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let input = text.to_owned();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output().ok()?;
    writer.join().ok()?.ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).ok())
        .flatten()
}
