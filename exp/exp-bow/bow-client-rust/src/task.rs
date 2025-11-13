use bow_core::job::Job;
use bow_core::message::{deserialize_from_arrow, serialize_to_arrow};
use serde::{Deserialize, Serialize};

/// Represents a task that can be executed
pub trait Task: Send + Sync {
    type Input: for<'de> Deserialize<'de> + Serialize;
    type Output: for<'de> Deserialize<'de> + Serialize;

    fn name(&self) -> &str;
    
    fn execute(&self, input: Self::Input) -> anyhow::Result<Self::Output>;
}

/// Helper to create a job from task input
pub fn create_job<T: Task>(
    task: &T,
    input: T::Input,
    priority: i32,
) -> anyhow::Result<Job> {
    let payload = serialize_to_arrow(&input)?;
    Ok(Job::new(task.name().to_string(), payload, priority))
}

/// Helper to extract task input from job
pub fn extract_input<T: for<'de> Deserialize<'de>>(job: &Job) -> anyhow::Result<T> {
    deserialize_from_arrow(&job.payload)
}

