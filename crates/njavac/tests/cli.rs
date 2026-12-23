use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn cli_writes_the_public_compile_result_of_every_source() {
    let directory = std::env::temp_dir().join(format!(
        "njavac-cli-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    let output = directory.join("out");
    std::fs::create_dir_all(&output).unwrap();
    let sources = ["First", "Second"].map(|name| {
        let text =
            format!("public class {name} {{ public static void main(String[] args) {{}} }}\n");
        let path = directory.join(format!("{name}.java"));
        std::fs::write(&path, &text).unwrap();
        (name, text, path)
    });

    let status = Command::new(env!("CARGO_BIN_EXE_njavac"))
        .arg("-d")
        .arg(&output)
        .args(sources.iter().map(|(_, _, path)| path))
        .status()
        .unwrap();
    assert!(status.success());
    for (name, text, _) in &sources {
        assert_eq!(
            std::fs::read(output.join(format!("{name}.class"))).unwrap(),
            njavac::compile(text, &format!("{name}.java")).unwrap(),
        );
    }

    std::fs::remove_dir_all(directory).unwrap();
}
