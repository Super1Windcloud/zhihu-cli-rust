use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};
use tempfile::TempDir;

const COMMANDS: &[&str] = &[
    "login",
    "logout",
    "status",
    "whoami",
    "search",
    "hot",
    "question",
    "answers",
    "answer",
    "feed",
    "feeds",
    "topic",
    "user",
    "user-answers",
    "user-articles",
    "followers",
    "following",
    "vote",
    "follow-question",
    "ask",
    "pin",
    "article",
    "delete-question",
    "delete-pin",
    "delete-article",
    "collections",
    "notifications",
];

fn command(home: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zhihu"));
    command
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("NO_COLOR", "1");
    command
}

fn run(home: &Path, args: &[&str]) -> Output {
    command(home, args)
        .output()
        .expect("run zhihu test command")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("CLI writes UTF-8")
}

#[test]
fn every_legacy_command_has_help() {
    let home = TempDir::new().expect("create isolated home");
    let result = run(home.path(), &["--help"]);
    assert!(result.status.success());
    let help = stdout(&result);
    for name in COMMANDS {
        assert!(
            help.lines()
                .any(|line| line.split_whitespace().next() == Some(name)),
            "{name} is absent from root help"
        );
        let output = run(home.path(), &[name, "--help"]);
        assert!(
            output.status.success() && stdout(&output).contains("Usage: zhihu"),
            "{name} help did not succeed: {output:?}"
        );
    }
    let result = run(home.path(), &["--version"]);
    assert!(result.status.success());
    assert_eq!(
        stdout(&result),
        concat!("zhihu-cli, version ", env!("CARGO_PKG_VERSION"), "\n")
    );
}

#[test]
fn validates_arguments_before_authentication() {
    let home = TempDir::new().expect("create isolated home");
    for args in [
        &["search", "测试", "--type", "bad"][..],
        &["answers", "123", "--sort", "bad"],
        &["question", "not-an-id"],
        &["question", "-32"],
        &["answer"],
        &["unknown-command"],
    ] {
        let result = run(home.path(), args);
        assert_eq!(result.status.code(), Some(2), "arguments: {args:?}");
    }
    let result = run(
        home.path(),
        &[
            "search",
            "中文问题 😀",
            "-t",
            "invalid",
            "-t",
            "topic",
            "-l",
            "invalid",
            "-l",
            "-١_٨٤٤٦٧٤٤٠٧٣٧٠٩٥٥١٦١٧",
            "-a",
            "0",
            "--json",
        ],
    );
    assert_eq!(result.status.code(), Some(1));
    assert!(stdout(&result).contains("Not authenticated"));
    let result = run(home.path(), &["question", "０３_٢"]);
    assert_eq!(result.status.code(), Some(1));
    assert!(stdout(&result).contains("Not authenticated"));
}

#[test]
fn cookie_file_uses_legacy_schema_and_logout_clears_it() {
    let home = TempDir::new().expect("create isolated home");
    let file = home.path().join(".zhihu-cli/cookies.json");
    let no_auth = run(home.path(), &["status"]);
    assert_eq!(no_auth.status.code(), Some(1));
    assert!(stdout(&no_auth).contains("Not authenticated"));

    let invalid = run(home.path(), &["login", "--cookie", "z_c0=fixture"]);
    assert_eq!(invalid.status.code(), Some(1));
    assert!(!file.exists());

    let input = "z_c0=fixture=1; _xsrf=test; d_c0=device; extra=中文";
    let login = run(home.path(), &["login", "--cookie", input]);
    assert!(login.status.success());
    assert!(stdout(&login).contains("Cookie saved"));
    let data: Value = serde_json::from_slice(&fs::read(&file).expect("read cookie file"))
        .expect("parse cookie JSON");
    assert_eq!(
        data,
        json!({"cookies":{"z_c0":"fixture=1","_xsrf":"test","d_c0":"device","extra":"中文"}})
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&file)
            .expect("get cookie mode")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert!(run(home.path(), &["status"]).status.success());
    assert!(run(home.path(), &["logout"]).status.success());
    assert!(!file.exists());
    assert!(run(home.path(), &["logout"]).status.success());
}

#[test]
fn status_can_read_legacy_non_string_cookie_values() {
    let home = TempDir::new().expect("create isolated home");
    let directory = home.path().join(".zhihu-cli");
    fs::create_dir(&directory).expect("create config directory");
    let saved = r#"{"cookies":{"z_c0":"fixture","_xsrf":"test","d_c0":123}}"#;
    let file = directory.join("cookies.json");
    fs::write(&file, saved).expect("write legacy cookie");
    let result = run(home.path(), &["status"]);
    assert!(result.status.success());
    assert_eq!(fs::read_to_string(file).expect("read legacy cookie"), saved);
}

#[test]
fn decline_delete_aborts_before_authentication() {
    let home = TempDir::new().expect("create isolated home");
    let mut child = command(home.path(), &["delete-pin", "456"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run confirmation flow");
    child
        .stdin
        .take()
        .expect("confirmation stdin")
        .write_all(b"n\n")
        .expect("decline delete");
    let result = child.wait_with_output().expect("get confirmation output");
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(
        stdout(&result),
        "Delete pin 456? This cannot be undone. [y/N]: "
    );
    assert_eq!(result.stderr, b"Aborted!\n");
}

#[test]
fn publish_checks_required_text_before_opening_session() {
    let home = TempDir::new().expect("create isolated home");
    for (args, message) in [
        (&["ask", "   "][..], "Title cannot be empty"),
        (&["pin", " \t "][..], "Title cannot be empty"),
        (&["article", "标题", "  "][..], "Content cannot be empty"),
    ] {
        let result = run(home.path(), args);
        assert_eq!(result.status.code(), Some(1), "arguments: {args:?}");
        assert!(stdout(&result).contains(message), "arguments: {args:?}");
    }
}
