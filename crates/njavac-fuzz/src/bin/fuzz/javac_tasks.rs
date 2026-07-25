//! Expectation-neutral execution of caller-supplied javac task ranges.

use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use crate::javac::{JavacWorker, assert_batch_classes};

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
            assert!(
                classes.insert(name.clone(), bytes).is_none(),
                "fuzz: javac worker emitted duplicate class {name} across tasks"
            );
        }
    }

    WorkerTaskOutput {
        classes,
        compile_time,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::Duration;

    use super::{execute_tasks_with, one_full_batch_task};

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
    #[should_panic(expected = "javac worker emitted duplicate class A across tasks")]
    fn worker_tasks_reject_duplicate_classes_across_tasks() {
        let units = [("A", "source-a"), ("A", "source-a-again")];
        let tasks = [0..1, 1..2];

        execute_tasks_with(&units, &tasks, |_| {
            (HashMap::from([("A".to_string(), vec![1])]), Duration::ZERO)
        });
    }
}
