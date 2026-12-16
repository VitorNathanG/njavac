//! Expectation-neutral execution of caller-supplied javac task ranges through
//! the persistent worker or the CLI.

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::javac::{InfrastructureFailure, JavacOutcome, JavacWorker, reset_dir, run_javac_batch};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum JavacTaskStatus {
    Accepted,
    Rejected,
    InfrastructureFailure(InfrastructureFailure),
}

pub(super) struct CliTaskOutput {
    pub(super) classes: HashMap<String, Vec<u8>>,
    pub(super) statuses: Vec<JavacTaskStatus>,
}

pub(super) struct WorkerTaskOutput {
    pub(super) classes: HashMap<String, Vec<u8>>,
    pub(super) statuses: Vec<JavacTaskStatus>,
    pub(super) compile_time: Duration,
}

impl CliTaskOutput {
    pub(super) fn infrastructure_failure(&self) -> Option<&InfrastructureFailure> {
        first_infrastructure_failure(&self.statuses)
    }
}

impl WorkerTaskOutput {
    pub(super) fn infrastructure_failure(&self) -> Option<&InfrastructureFailure> {
        first_infrastructure_failure(&self.statuses)
    }
}

pub(super) fn execute_worker_tasks(
    worker: &mut JavacWorker,
    units: &[(&str, &str)],
    tasks: &[Range<usize>],
) -> WorkerTaskOutput {
    execute_tasks_with(units, tasks, |task_units| {
        let start = Instant::now();
        let outcome = worker.compile_batch(task_units);
        (outcome, start.elapsed())
    })
}

pub(super) fn execute_cli_tasks(
    javac: &str,
    task_root: &Path,
    units: &[(&str, &Path)],
    tasks: &[Range<usize>],
) -> CliTaskOutput {
    execute_cli_tasks_with(task_root, units, tasks, |out, argfile| {
        run_javac_batch(javac, out, argfile)
    })
}

fn execute_cli_tasks_with(
    task_root: &Path,
    units: &[(&str, &Path)],
    tasks: &[Range<usize>],
    mut execute: impl FnMut(&Path, &Path) -> JavacOutcome<()>,
) -> CliTaskOutput {
    let mut output = CliTaskOutput {
        classes: HashMap::new(),
        statuses: Vec::with_capacity(tasks.len()),
    };
    for (_, source) in units {
        if source.starts_with(task_root) {
            push_infrastructure(
                &mut output.statuses,
                format!(
                    "CLI task root {} contains source {}",
                    task_root.display(),
                    source.display()
                ),
            );
            return output;
        }
    }

    if let Err(error) = validate_task_ranges(tasks, units.len()).and_then(|()| reset_dir(task_root))
    {
        output
            .statuses
            .push(JavacTaskStatus::InfrastructureFailure(error));
        return output;
    }

    for (task_index, task) in tasks.iter().enumerate() {
        let task_units = &units[task.clone()];
        let expected = match expected_names(task_units.iter().map(|(name, _)| *name)) {
            Ok(expected) => expected,
            Err(error) => {
                output
                    .statuses
                    .push(JavacTaskStatus::InfrastructureFailure(error));
                return output;
            }
        };
        let task_dir = task_root.join(format!("task-{task_index}"));
        let out = task_dir.join("out");
        let argfile = task_dir.join("files.txt");
        if let Err(error) = reset_dir(&out) {
            output
                .statuses
                .push(JavacTaskStatus::InfrastructureFailure(error));
            return output;
        }

        let mut argfile_body = String::new();
        for (_, source) in task_units {
            argfile_body.push_str(&source.display().to_string());
            argfile_body.push('\n');
        }
        if let Err(error) = std::fs::write(&argfile, argfile_body) {
            push_infrastructure(
                &mut output.statuses,
                format!("cannot write javac argfile {}: {error}", argfile.display()),
            );
            return output;
        }

        let command = execute(&out, &argfile);
        let collected = collect_cli_classes(&out, &expected);
        let (mut status, task_classes) = combine_cli_outcomes(command, collected);
        if matches!(status, JavacTaskStatus::Accepted) {
            status = accepted_missing_class(status, &task_classes, &expected);
        }
        if let Err(error) = merge_classes(&mut output.classes, task_classes) {
            status = JavacTaskStatus::InfrastructureFailure(error);
        }
        let infrastructure = matches!(status, JavacTaskStatus::InfrastructureFailure(_));
        output.statuses.push(status);
        if infrastructure {
            return output;
        }
    }

    output
}

fn execute_tasks_with(
    units: &[(&str, &str)],
    tasks: &[Range<usize>],
    mut execute: impl FnMut(&[(&str, &str)]) -> (JavacOutcome<HashMap<String, Vec<u8>>>, Duration),
) -> WorkerTaskOutput {
    let mut output = WorkerTaskOutput {
        classes: HashMap::new(),
        statuses: Vec::with_capacity(tasks.len()),
        compile_time: Duration::ZERO,
    };
    if let Err(error) = validate_task_ranges(tasks, units.len()) {
        output
            .statuses
            .push(JavacTaskStatus::InfrastructureFailure(error));
        return output;
    }

    for task in tasks {
        let task_units = &units[task.clone()];
        let expected = match expected_names(task_units.iter().map(|(name, _)| *name)) {
            Ok(expected) => expected,
            Err(error) => {
                output
                    .statuses
                    .push(JavacTaskStatus::InfrastructureFailure(error));
                return output;
            }
        };
        let (outcome, task_time) = execute(task_units);
        output.compile_time += task_time;
        let (mut status, task_classes) = outcome_parts(outcome);
        if let Err(error) = validate_worker_classes(&task_classes, &expected) {
            status = JavacTaskStatus::InfrastructureFailure(error);
        }
        if matches!(status, JavacTaskStatus::Accepted) {
            status = accepted_missing_class(status, &task_classes, &expected);
        }
        if let Err(error) = merge_classes(&mut output.classes, task_classes) {
            status = JavacTaskStatus::InfrastructureFailure(error);
        }
        let infrastructure = matches!(status, JavacTaskStatus::InfrastructureFailure(_));
        output.statuses.push(status);
        if infrastructure {
            return output;
        }
    }

    output
}

fn first_infrastructure_failure(statuses: &[JavacTaskStatus]) -> Option<&InfrastructureFailure> {
    statuses.iter().find_map(|status| match status {
        JavacTaskStatus::InfrastructureFailure(error) => Some(error),
        JavacTaskStatus::Accepted | JavacTaskStatus::Rejected => None,
    })
}

fn push_infrastructure(statuses: &mut Vec<JavacTaskStatus>, detail: impl Into<String>) {
    statuses.push(JavacTaskStatus::InfrastructureFailure(
        InfrastructureFailure::new(detail),
    ));
}

fn validate_task_ranges(
    tasks: &[Range<usize>],
    unit_count: usize,
) -> Result<(), InfrastructureFailure> {
    let mut cursor = 0;
    for (index, task) in tasks.iter().enumerate() {
        if task.start >= task.end || task.end > unit_count {
            return Err(InfrastructureFailure::new(format!(
                "invalid javac task {index} range {task:?} for {unit_count} units"
            )));
        }
        if task.start != cursor {
            return Err(InfrastructureFailure::new(format!(
                "javac task {index} starts at {}, expected {cursor}",
                task.start
            )));
        }
        cursor = task.end;
    }
    if cursor != unit_count {
        return Err(InfrastructureFailure::new(format!(
            "javac tasks cover {cursor} of {unit_count} units"
        )));
    }
    Ok(())
}

fn expected_names<'a>(
    names: impl IntoIterator<Item = &'a str>,
) -> Result<std::collections::HashSet<&'a str>, InfrastructureFailure> {
    let mut expected = std::collections::HashSet::new();
    for name in names {
        if !expected.insert(name) {
            return Err(InfrastructureFailure::new(format!(
                "duplicate expected class {name} in one javac task"
            )));
        }
    }
    Ok(expected)
}

fn outcome_parts<T>(outcome: JavacOutcome<T>) -> (JavacTaskStatus, T) {
    match outcome {
        JavacOutcome::Accepted(output) => (JavacTaskStatus::Accepted, output),
        JavacOutcome::Rejected(output) => (JavacTaskStatus::Rejected, output),
        JavacOutcome::InfrastructureFailure { error, partial } => {
            (JavacTaskStatus::InfrastructureFailure(error), partial)
        }
    }
}

fn accepted_missing_class(
    status: JavacTaskStatus,
    classes: &HashMap<String, Vec<u8>>,
    expected: &std::collections::HashSet<&str>,
) -> JavacTaskStatus {
    match expected.iter().find(|name| !classes.contains_key(**name)) {
        Some(name) => JavacTaskStatus::InfrastructureFailure(InfrastructureFailure::new(format!(
            "successful javac task omitted expected class {name}"
        ))),
        None => status,
    }
}

fn validate_worker_classes(
    classes: &HashMap<String, Vec<u8>>,
    expected: &std::collections::HashSet<&str>,
) -> Result<(), InfrastructureFailure> {
    if let Some(name) = classes
        .keys()
        .find(|name| !expected.contains(name.as_str()))
    {
        return Err(InfrastructureFailure::new(format!(
            "javac worker emitted unexpected class {name}; auxiliary classes cannot be ignored"
        )));
    }
    Ok(())
}

fn collect_cli_classes(
    out: &Path,
    expected: &std::collections::HashSet<&str>,
) -> JavacOutcome<HashMap<String, Vec<u8>>> {
    let mut classes = HashMap::new();
    let entries = match std::fs::read_dir(out) {
        Ok(entries) => entries,
        Err(error) => {
            return JavacOutcome::InfrastructureFailure {
                error: InfrastructureFailure::new(format!(
                    "cannot read javac output directory {}: {error}",
                    out.display()
                )),
                partial: classes,
            };
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                return JavacOutcome::InfrastructureFailure {
                    error: InfrastructureFailure::new(format!(
                        "cannot read entry in javac output directory {}: {error}",
                        out.display()
                    )),
                    partial: classes,
                };
            }
        };
        let path = entry.path();
        if path.extension() != Some(std::ffi::OsStr::new("class")) {
            continue;
        }
        let Some(name) = path.file_stem().and_then(std::ffi::OsStr::to_str) else {
            return JavacOutcome::InfrastructureFailure {
                error: InfrastructureFailure::new(format!(
                    "javac emitted a class with a non-UTF-8 filename at {}",
                    path.display()
                )),
                partial: classes,
            };
        };
        if !expected.contains(name) {
            return JavacOutcome::InfrastructureFailure {
                error: InfrastructureFailure::new(format!(
                    "unexpected class {} in javac output; auxiliary classes cannot be ignored",
                    path.display()
                )),
                partial: classes,
            };
        }
        match std::fs::read(&path) {
            Ok(bytes) => {
                if classes.insert(name.to_string(), bytes).is_some() {
                    return JavacOutcome::InfrastructureFailure {
                        error: InfrastructureFailure::new(format!(
                            "duplicate class {name} in javac output"
                        )),
                        partial: classes,
                    };
                }
            }
            Err(error) => {
                return JavacOutcome::InfrastructureFailure {
                    error: InfrastructureFailure::new(format!(
                        "cannot read javac class {}: {error}",
                        path.display()
                    )),
                    partial: classes,
                };
            }
        }
    }
    JavacOutcome::Accepted(classes)
}

fn combine_cli_outcomes(
    command: JavacOutcome<()>,
    collected: JavacOutcome<HashMap<String, Vec<u8>>>,
) -> (JavacTaskStatus, HashMap<String, Vec<u8>>) {
    let (command_status, ()) = outcome_parts(command);
    let (collection_status, classes) = outcome_parts(collected);
    let status = match (command_status, collection_status) {
        (JavacTaskStatus::InfrastructureFailure(error), _) => {
            JavacTaskStatus::InfrastructureFailure(error)
        }
        (_, JavacTaskStatus::InfrastructureFailure(error)) => {
            JavacTaskStatus::InfrastructureFailure(error)
        }
        (JavacTaskStatus::Accepted, JavacTaskStatus::Accepted) => JavacTaskStatus::Accepted,
        (JavacTaskStatus::Rejected, JavacTaskStatus::Accepted) => JavacTaskStatus::Rejected,
        (_, JavacTaskStatus::Rejected) => unreachable!("class collection never rejects"),
    };
    (status, classes)
}

fn merge_classes(
    classes: &mut HashMap<String, Vec<u8>>,
    task_classes: HashMap<String, Vec<u8>>,
) -> Result<(), InfrastructureFailure> {
    for (name, bytes) in task_classes {
        if classes.contains_key(&name) {
            return Err(InfrastructureFailure::new(format!(
                "javac emitted duplicate class {name} across tasks"
            )));
        }
        classes.insert(name, bytes);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ops::Range;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use super::{JavacTaskStatus, execute_cli_tasks_with, execute_tasks_with};
    use crate::javac::{InfrastructureFailure, JavacOutcome};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> TestDir {
            let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "njavac-fuzz-{label}-{}-{serial}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create test dir");
            TestDir(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn worker_tasks_execute_supplied_ranges_in_order_and_merge_outputs() {
        let units = [("A", "source-a"), ("B", "source-b"), ("C", "source-c")];
        let tasks = [0..2, 2..3];
        let mut calls = Vec::new();
        let mut call = 0u8;

        let output = execute_tasks_with(&units, &tasks, |selected| {
            calls.push(
                selected
                    .iter()
                    .map(|(name, _)| (*name).to_string())
                    .collect::<Vec<_>>(),
            );
            call += 1;
            let classes = selected
                .iter()
                .map(|(name, _)| ((*name).to_string(), vec![call]))
                .collect();
            (
                JavacOutcome::Accepted(classes),
                Duration::from_millis(u64::from(call)),
            )
        });

        assert_eq!(
            calls,
            [
                vec!["A".to_string(), "B".to_string()],
                vec!["C".to_string()]
            ]
        );
        assert_eq!(output.classes["A"], [1]);
        assert_eq!(output.classes["B"], [1]);
        assert_eq!(output.classes["C"], [2]);
        assert_eq!(
            output.statuses,
            [JavacTaskStatus::Accepted, JavacTaskStatus::Accepted]
        );
        assert_eq!(output.compile_time, Duration::from_millis(3));
    }

    #[test]
    fn worker_tasks_validate_each_task_against_its_own_names() {
        let units = [("A", "source-a"), ("B", "source-b")];
        let tasks = [0..1, 1..2];
        let mut first = true;

        let output = execute_tasks_with(&units, &tasks, |_| {
            let classes = if first {
                first = false;
                HashMap::from([("B".to_string(), vec![1])])
            } else {
                HashMap::new()
            };
            (JavacOutcome::Accepted(classes), Duration::ZERO)
        });
        assert!(output.infrastructure_failure().is_some());
    }

    #[test]
    fn worker_tasks_reject_duplicate_classes_across_tasks() {
        let units = [("A", "source-a"), ("A", "source-a-again")];
        let tasks = [0..1, 1..2];

        let output = execute_tasks_with(&units, &tasks, |_| {
            (
                JavacOutcome::Accepted(HashMap::from([("A".to_string(), vec![1])])),
                Duration::ZERO,
            )
        });
        assert!(output.infrastructure_failure().is_some());
        assert_eq!(output.classes["A"], [1]);
    }

    #[test]
    fn worker_tasks_preserve_partial_output_on_infrastructure_failure() {
        let units = [("A", "source-a"), ("B", "source-b")];
        let output = execute_tasks_with(&units, &[Range { start: 0, end: 2 }], |_| {
            (
                JavacOutcome::InfrastructureFailure {
                    error: InfrastructureFailure::new("worker exception"),
                    partial: HashMap::from([("A".to_string(), vec![1])]),
                },
                Duration::from_millis(2),
            )
        });

        assert_eq!(output.classes["A"], [1]);
        assert_eq!(output.compile_time, Duration::from_millis(2));
        assert_eq!(
            output.infrastructure_failure().map(|error| error.detail()),
            Some("worker exception")
        );
    }

    #[test]
    fn cli_tasks_isolate_outputs_retain_statuses_and_merge_classes() {
        let temp = TestDir::new("cli-isolation");
        let src = temp.path().join("src");
        let task_root = temp.path().join("cli-tasks");
        std::fs::create_dir_all(&src).expect("create source dir");
        std::fs::create_dir_all(&task_root).expect("create task root");
        std::fs::write(task_root.join("stale"), b"stale").expect("write stale file");

        let paths = [src.join("A.java"), src.join("B.java"), src.join("C.java")];
        for (index, path) in paths.iter().enumerate() {
            std::fs::write(path, format!("source-{index}")).expect("write source");
        }
        let units = [
            ("A", paths[0].as_path()),
            ("B", paths[1].as_path()),
            ("C", paths[2].as_path()),
        ];
        let tasks = [0..2, 2..3];
        let mut call = 0usize;

        let output = execute_cli_tasks_with(&task_root, &units, &tasks, |out, argfile| {
            assert_eq!(std::fs::read_dir(out).expect("read output").count(), 0);
            let expected = if call == 0 {
                format!("{}\n{}\n", paths[0].display(), paths[1].display())
            } else {
                format!("{}\n", paths[2].display())
            };
            assert_eq!(
                std::fs::read_to_string(argfile).expect("read argfile"),
                expected
            );

            if call == 0 {
                std::fs::write(out.join("A.class"), [1]).expect("write A class");
            } else {
                std::fs::write(out.join("C.class"), [3]).expect("write C class");
            }
            call += 1;
            if call == 2 {
                JavacOutcome::Accepted(())
            } else {
                JavacOutcome::Rejected(())
            }
        });

        assert!(!task_root.join("stale").exists());
        assert_eq!(
            output.statuses,
            [JavacTaskStatus::Rejected, JavacTaskStatus::Accepted]
        );
        assert_eq!(output.classes["A"], [1]);
        assert_eq!(output.classes["C"], [3]);
        assert!(!output.classes.contains_key("B"));
        for (index, path) in paths.iter().enumerate() {
            assert_eq!(
                std::fs::read_to_string(path).expect("read source"),
                format!("source-{index}")
            );
        }
    }

    #[test]
    fn cli_tasks_propagate_class_read_errors() {
        let temp = TestDir::new("cli-absent");
        let src = temp.path().join("src");
        let task_root = temp.path().join("cli-tasks");
        std::fs::create_dir_all(&src).expect("create source dir");
        let paths = [src.join("A.java"), src.join("B.java")];
        for path in &paths {
            std::fs::write(path, b"source").expect("write source");
        }
        let units = [("A", paths[0].as_path()), ("B", paths[1].as_path())];

        let output = execute_cli_tasks_with(
            &task_root,
            &units,
            &[Range { start: 0, end: 2 }],
            |out, _| {
                std::fs::create_dir(out.join("B.class")).expect("create unreadable class path");
                JavacOutcome::Rejected(())
            },
        );

        assert!(output.classes.is_empty());
        assert!(output.infrastructure_failure().is_some());
    }

    #[test]
    fn cli_tasks_reject_overlapping_root_before_reset() {
        let temp = TestDir::new("cli-overlap");
        let task_root = temp.path().join("cli-tasks");
        std::fs::create_dir_all(&task_root).expect("create task root");
        let source = task_root.join("A.java");
        std::fs::write(&source, b"source").expect("write source");
        let units = [("A", source.as_path())];

        let output =
            execute_cli_tasks_with(&task_root, &units, &[Range { start: 0, end: 1 }], |_, _| {
                JavacOutcome::Accepted(())
            });

        assert!(output.infrastructure_failure().is_some());
        assert_eq!(std::fs::read(&source).expect("source survived"), b"source");
    }

    #[test]
    fn cli_tasks_validate_each_task_against_its_own_names() {
        let temp = TestDir::new("cli-wrong-task");
        let src = temp.path().join("src");
        let task_root = temp.path().join("cli-tasks");
        std::fs::create_dir_all(&src).expect("create source dir");
        let paths = [src.join("A.java"), src.join("B.java")];
        for path in &paths {
            std::fs::write(path, b"source").expect("write source");
        }
        let units = [("A", paths[0].as_path()), ("B", paths[1].as_path())];

        let output = execute_cli_tasks_with(&task_root, &units, &[0..1, 1..2], |out, _| {
            std::fs::write(out.join("B.class"), [2]).expect("write wrong-task class");
            JavacOutcome::Accepted(())
        });
        assert!(output.infrastructure_failure().is_some());
    }

    #[test]
    fn cli_tasks_reject_duplicate_classes_across_tasks() {
        let temp = TestDir::new("cli-duplicate");
        let src = temp.path().join("src");
        let task_root = temp.path().join("cli-tasks");
        std::fs::create_dir_all(&src).expect("create source dir");
        let paths = [src.join("A1.java"), src.join("A2.java")];
        for path in &paths {
            std::fs::write(path, b"source").expect("write source");
        }
        let units = [("A", paths[0].as_path()), ("A", paths[1].as_path())];

        let output = execute_cli_tasks_with(&task_root, &units, &[0..1, 1..2], |out, _| {
            std::fs::write(out.join("A.class"), [1]).expect("write class");
            JavacOutcome::Accepted(())
        });
        assert!(output.infrastructure_failure().is_some());
        assert_eq!(output.classes["A"], [1]);
    }

    #[test]
    fn successful_cli_task_missing_expected_output_is_infrastructure() {
        let temp = TestDir::new("cli-missing-success");
        let src = temp.path().join("src");
        let task_root = temp.path().join("cli-tasks");
        std::fs::create_dir_all(&src).expect("create source dir");
        let source = src.join("A.java");
        std::fs::write(&source, b"source").expect("write source");

        let output = execute_cli_tasks_with(
            &task_root,
            &[("A", source.as_path())],
            &[Range { start: 0, end: 1 }],
            |_, _| JavacOutcome::Accepted(()),
        );

        assert_eq!(
            output.infrastructure_failure().map(|error| error.detail()),
            Some("successful javac task omitted expected class A")
        );
    }
}
