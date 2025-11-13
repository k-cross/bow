use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Represents a job in the system
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: Uuid,
    pub task_name: String,
    pub payload: Vec<u8>, // Arrow-serialized data
    pub created_at: DateTime<Utc>,
    pub status: JobStatus,
    pub retries: u32,
    pub max_retries: u32,
    pub priority: i32,
}

/// Status of a job
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobStatus {
    Pending,
    Queued,
    Running,
    Completed,
    Failed,
    Retrying,
}

/// Result of a job execution
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobResult {
    pub job_id: Uuid,
    pub status: JobStatus,
    pub result: Option<Vec<u8>>, // Arrow-serialized result
    pub error: Option<String>,
    pub completed_at: DateTime<Utc>,
}

impl Job {
    pub fn new(task_name: String, payload: Vec<u8>, priority: i32) -> Self {
        Self {
            id: Uuid::new_v4(),
            task_name,
            payload,
            created_at: Utc::now(),
            status: JobStatus::Pending,
            retries: 0,
            max_retries: 3,
            priority,
        }
    }

    pub fn with_max_retries(mut self, max_retries: u32) -> Self {
        self.max_retries = max_retries;
        self
    }

    pub fn can_retry(&self) -> bool {
        self.retries < self.max_retries
    }

    pub fn increment_retry(&mut self) {
        self.retries += 1;
        self.status = JobStatus::Retrying;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_job_creation() {
        let job = Job::new("test_task".to_string(), vec![1, 2, 3], 5);
        assert_eq!(job.task_name, "test_task");
        assert_eq!(job.payload, vec![1, 2, 3]);
        assert_eq!(job.priority, 5);
        assert_eq!(job.status, JobStatus::Pending);
        assert_eq!(job.retries, 0);
        assert_eq!(job.max_retries, 3);
    }

    #[test]
    fn test_job_with_max_retries() {
        let job = Job::new("test_task".to_string(), vec![], 0).with_max_retries(5);
        assert_eq!(job.max_retries, 5);
    }

    #[test]
    fn test_job_can_retry() {
        let mut job = Job::new("test_task".to_string(), vec![], 0).with_max_retries(3);
        assert!(job.can_retry());
        
        job.retries = 2;
        assert!(job.can_retry());
        
        job.retries = 3;
        assert!(!job.can_retry());
    }

    #[test]
    fn test_job_increment_retry() {
        let mut job = Job::new("test_task".to_string(), vec![], 0);
        assert_eq!(job.retries, 0);
        assert_eq!(job.status, JobStatus::Pending);
        
        job.increment_retry();
        assert_eq!(job.retries, 1);
        assert_eq!(job.status, JobStatus::Retrying);
    }
}

