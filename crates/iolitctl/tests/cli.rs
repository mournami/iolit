use std::process::Command;

#[test]
fn help_and_json_argument_errors_work_without_a_service() {
    let help = Command::new(env!("CARGO_BIN_EXE_iolitctl"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    assert!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains("report <файл>")
    );
    let invalid = Command::new(env!("CARGO_BIN_EXE_iolitctl"))
        .args(["--json", "on", "unexpected"])
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    let response: serde_json::Value = serde_json::from_slice(&invalid.stdout).unwrap();
    assert_eq!(response["ok"], false);
    assert!(response["error"].as_str().unwrap().contains("iolitctl"));
    assert!(invalid.stderr.is_empty());
}
