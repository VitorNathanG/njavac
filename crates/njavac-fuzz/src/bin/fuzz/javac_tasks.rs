//! Expectation-neutral execution of caller-supplied javac task ranges through
//! the persistent worker or the CLI.

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::javac::{
    JavacWorker, assert_batch_classes, assert_no_unexpected_classes, reset_dir, run_javac_batch,
};

pub(super) struct CliTaskOutput {
    pub(super) classes: HashMap<String, Vec<u8>>,
    pub(super) statuses: Vec<bool>,
}

pub(super) struct WorkerTaskOutput {
    pub(super) classes: HashMap<String, Vec<u8>>,
    pub(super) compile_time: Duration,
}

pub(super) fn one_full_batch_task(unit_count: usize) -> [Range<usize>; 1] {
    [0..unit_count]
}

pub(super) fn execute_worker_tasks(
    worker: &mut JavacWorker,
    units: &[(&str, &str)],
    tasks: &[Range<usize>],
) -> WorkerTaskOutput {
    execute_tasks_with(units, tasks, |task_units| {
        let start = Instant::now();
        let classes = worker.compile_batch(task_units);
        (classes, start.elapsed())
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
    mut execute: impl FnMut(&Path, &Path) -> bool,
) -> CliTaskOutput {
    for (_, source) in units {
        assert!(
            !source.starts_with(task_root),
            "fuzz: CLI task root {} contains source {}",
            task_root.display(),
            source.display()
        );
    }

    reset_dir(task_root);
    let mut classes = HashMap::new();
    let mut statuses = Vec::with_capacity(tasks.len());

    for (task_index, task) in tasks.iter().enumerate() {
        let task_units = &units[task.clone()];
        let task_dir = task_root.join(format!("task-{task_index}"));
        let out = task_dir.join("out");
        let argfile = task_dir.join("files.txt");
        reset_dir(&out);

        let mut argfile_body = String::new();
        for (_, source) in task_units {
            argfile_body.push_str(&source.display().to_string());
            argfile_body.push('\n');
        }
        std::fs::write(&argfile, argfile_body).expect("write argfile");

        statuses.push(execute(&out, &argfile));
        assert_no_unexpected_classes(&out, task_units.iter().map(|(name, _)| *name));
        for (name, _) in task_units {
            if let Ok(bytes) = std::fs::read(out.join(format!("{name}.class"))) {
                insert_class(&mut classes, (*name).to_string(), bytes);
            }
        }
    }

    CliTaskOutput { classes, statuses }
}

fn execute_tasks_with(
    units: &[(&str, &str)],
    tasks: &[Range<usize>],
    mut execute: impl FnMut(&[(&str, &str)]) -> (HashMap<String, Vec<u8>>, Duration),
) -> WorkerTaskOutput {
    let mut classes = HashMap::new();
    let mut compile_time = Duration::ZERO;

    for task in tasks {
        let task_units = &units[task.clone()];
        let (task_classes, task_time) = execute(task_units);
        compile_time += task_time;
        assert_batch_classes(&task_classes, task_units.iter().map(|(name, _)| *name));

        for (name, bytes) in task_classes {
            insert_class(&mut classes, name, bytes);
        }
    }

    WorkerTaskOutput {
        classes,
        compile_time,
    }
}

fn insert_class(classes: &mut HashMap<String, Vec<u8>>, name: String, bytes: Vec<u8>) {
    assert!(
        classes.insert(name.clone(), bytes).is_none(),
        "fuzz: javac emitted duplicate class {name} across tasks"
    );
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use super::{execute_cli_tasks_with, execute_tasks_with, one_full_batch_task};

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
    fn one_full_batch_task_is_exactly_the_outer_batch() {
        assert_eq!(one_full_batch_task(0), [0..0]);
        assert_eq!(one_full_batch_task(7), [0..7]);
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
            (classes, Duration::from_millis(u64::from(call)))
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
        assert_eq!(output.compile_time, Duration::from_millis(3));
    }

    #[test]
    #[should_panic(expected = "javac worker emitted unexpected class B")]
    fn worker_tasks_validate_each_task_against_its_own_names() {
        let units = [("A", "source-a"), ("B", "source-b")];
        let tasks = [0..1, 1..2];
        let mut first = true;

        execute_tasks_with(&units, &tasks, |_| {
            let classes = if first {
                first = false;
                HashMap::from([("B".to_string(), vec![1])])
            } else {
                HashMap::new()
            };
            (classes, Duration::ZERO)
        });
    }

    #[test]
    #[should_panic(expected = "javac emitted duplicate class A across tasks")]
    fn worker_tasks_reject_duplicate_classes_across_tasks() {
        let units = [("A", "source-a"), ("A", "source-a-again")];
        let tasks = [0..1, 1..2];

        execute_tasks_with(&units, &tasks, |_| {
            (HashMap::from([("A".to_string(), vec![1])]), Duration::ZERO)
        });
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
            call == 2
        });

        assert!(!task_root.join("stale").exists());
        assert_eq!(output.statuses, [false, true]);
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
    fn cli_tasks_treat_missing_and_unreadable_expected_outputs_as_absent() {
        let temp = TestDir::new("cli-absent");
        let src = temp.path().join("src");
        let task_root = temp.path().join("cli-tasks");
        std::fs::create_dir_all(&src).expect("create source dir");
        let paths = [src.join("A.java"), src.join("B.java")];
        for path in &paths {
            std::fs::write(path, b"source").expect("write source");
        }
        let units = [("A", paths[0].as_path()), ("B", paths[1].as_path())];

        let output = execute_cli_tasks_with(&task_root, &units, &[0..2], |out, _| {
            std::fs::create_dir(out.join("B.class")).expect("create unreadable class path");
            false
        });

        assert!(output.classes.is_empty());
        assert_eq!(output.statuses, [false]);
    }

    #[test]
    fn cli_tasks_reject_overlapping_root_before_reset() {
        let temp = TestDir::new("cli-overlap");
        let task_root = temp.path().join("cli-tasks");
        std::fs::create_dir_all(&task_root).expect("create task root");
        let source = task_root.join("A.java");
        std::fs::write(&source, b"source").expect("write source");
        let units = [("A", source.as_path())];

        let result = std::panic::catch_unwind(|| {
            execute_cli_tasks_with(&task_root, &units, &[0..1], |_, _| true)
        });

        assert!(result.is_err());
        assert_eq!(std::fs::read(&source).expect("source survived"), b"source");
    }

    #[test]
    #[should_panic(expected = "unexpected class B.class in javac output")]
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

        execute_cli_tasks_with(&task_root, &units, &[0..1, 1..2], |out, _| {
            std::fs::write(out.join("B.class"), [2]).expect("write wrong-task class");
            true
        });
    }

    #[test]
    #[should_panic(expected = "javac emitted duplicate class A across tasks")]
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

        execute_cli_tasks_with(&task_root, &units, &[0..1, 1..2], |out, _| {
            std::fs::write(out.join("A.class"), [1]).expect("write class");
            true
        });
    }
}
