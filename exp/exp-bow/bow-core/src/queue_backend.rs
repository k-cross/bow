use crate::job::Job;
use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;
use uuid::Uuid;

/// Configuration for queue backends
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum QueueBackendConfig {
    /// No external queue (only direct TCP connections)
    None,
    /// Redis queue configuration
    Redis {
        url: String,
        queue_name: String,
        poll_interval_ms: u64,
    },
    /// AWS SQS configuration
    Sqs {
        queue_url: String,
        region: String,
        poll_interval_ms: u64,
        max_messages: Option<i32>,
    },
}

impl Default for QueueBackendConfig {
    fn default() -> Self {
        QueueBackendConfig::None
    }
}

/// Trait for queue backends that can receive jobs
#[async_trait]
pub trait QueueBackend: Send + Sync {
    /// Poll for new jobs from the queue
    async fn poll_jobs(&self) -> Result<Vec<Job>>;
    
    /// Acknowledge that a job was processed successfully
    async fn acknowledge_job(&self, job_id: &str) -> Result<()>;
    
    /// Return a job to the queue (for retries)
    async fn requeue_job(&self, job: &Job) -> Result<()>;
}

/// Redis queue backend implementation
pub struct RedisQueueBackend {
    client: redis::Client,
    queue_name: String,
    poll_interval: Duration,
}

impl RedisQueueBackend {
    pub async fn new(url: &str, queue_name: &str, poll_interval_ms: u64) -> Result<Self> {
        let client = redis::Client::open(url)?;
        Ok(Self {
            client,
            queue_name: queue_name.to_string(),
            poll_interval: Duration::from_millis(poll_interval_ms),
        })
    }
}

#[async_trait]
impl QueueBackend for RedisQueueBackend {
    async fn poll_jobs(&self) -> Result<Vec<Job>> {
        let mut conn = self.client.get_async_connection().await?;
        
        // Use BLPOP to block until a job is available
        let result: Option<(String, Vec<u8>)> = redis::cmd("BLPOP")
            .arg(&self.queue_name)
            .arg(self.poll_interval.as_secs() as usize)
            .query_async(&mut conn)
            .await?;
        
        if let Some((_, data)) = result {
            // Deserialize job from Arrow format
            let job: Job = bincode::deserialize(&data)?;
            Ok(vec![job])
        } else {
            Ok(vec![])
        }
    }
    
    async fn acknowledge_job(&self, job_id: &str) -> Result<()> {
        // Redis doesn't require explicit acknowledgment for BLPOP
        // Jobs are removed when popped
        Ok(())
    }
    
    async fn requeue_job(&self, job: &Job) -> Result<()> {
        let mut conn = self.client.get_async_connection().await?;
        let data = bincode::serialize(job)?;
        
        // Use RPUSH to add job back to the queue
        redis::cmd("RPUSH")
            .arg(&self.queue_name)
            .arg(data)
            .query_async(&mut conn)
            .await?;
        
        Ok(())
    }
}

/// AWS SQS queue backend implementation
pub struct SqsQueueBackend {
    client: aws_sdk_sqs::Client,
    queue_url: String,
    poll_interval: Duration,
    max_messages: i32,
    receipt_handles: Arc<tokio::sync::RwLock<std::collections::HashMap<uuid::Uuid, String>>>,
}

impl SqsQueueBackend {
    pub async fn new(
        queue_url: &str,
        region: &str,
        poll_interval_ms: u64,
        max_messages: Option<i32>,
    ) -> Result<Self> {
        let config = aws_config::defaults(aws_config::BehaviorVersion::latest())
            .region(aws_config::Region::new(region.to_string()))
            .load()
            .await;
        
        let client = aws_sdk_sqs::Client::new(&config);
        
        Ok(Self {
            client,
            queue_url: queue_url.to_string(),
            poll_interval: Duration::from_millis(poll_interval_ms),
            max_messages: max_messages.unwrap_or(10),
            receipt_handles: Arc::new(RwLock::new(std::collections::HashMap::new())),
        })
    }
}

#[async_trait]
impl QueueBackend for SqsQueueBackend {
    async fn poll_jobs(&self) -> Result<Vec<Job>> {
        let receive_result = self
            .client
            .receive_message()
            .queue_url(&self.queue_url)
            .max_number_of_messages(self.max_messages)
            .wait_time_seconds(self.poll_interval.as_secs() as i32)
            .send()
            .await?;
        
        let mut jobs = Vec::new();
        let mut receipt_handles = self.receipt_handles.write().await;
        
        let messages = receive_result.messages();
        if !messages.is_empty() {
            for message in messages {
                if let (Some(body), Some(receipt_handle)) = (message.body(), message.receipt_handle()) {
                    // Parse job from message body
                    // Assuming the body contains bincode-serialized job data
                    use base64::{Engine as _, engine::general_purpose};
                    let job_data = general_purpose::STANDARD.decode(body)?;
                    let job: Job = bincode::deserialize(&job_data)?;
                    
                    // Store receipt handle for later acknowledgment
                    receipt_handles.insert(job.id, receipt_handle.to_string());
                    jobs.push(job);
                }
            }
        }
        
        Ok(jobs)
    }
    
    async fn acknowledge_job(&self, job_id: &str) -> Result<()> {
        let job_uuid = Uuid::parse_str(job_id)?;
        let receipt_handle = {
            let receipt_handles = self.receipt_handles.read().await;
            receipt_handles.get(&job_uuid).cloned()
        };
        
        if let Some(receipt_handle) = receipt_handle {
            // Delete message from SQS queue
            self.client
                .delete_message()
                .queue_url(&self.queue_url)
                .receipt_handle(&receipt_handle)
                .send()
                .await?;
            
            // Remove from tracking
            let mut receipt_handles = self.receipt_handles.write().await;
            receipt_handles.remove(&job_uuid);
        }
        
        Ok(())
    }
    
    async fn requeue_job(&self, job: &Job) -> Result<()> {
        let job_data = bincode::serialize(job)?;
        use base64::{Engine as _, engine::general_purpose};
        let body = general_purpose::STANDARD.encode(job_data);
        
        self.client
            .send_message()
            .queue_url(&self.queue_url)
            .message_body(body)
            .send()
            .await?;
        
        Ok(())
    }
}

/// Create a queue backend from configuration
pub async fn create_queue_backend(
    config: &QueueBackendConfig,
) -> Result<Option<Box<dyn QueueBackend>>> {
    match config {
        QueueBackendConfig::None => Ok(None),
        QueueBackendConfig::Redis {
            url,
            queue_name,
            poll_interval_ms,
        } => {
            let backend = RedisQueueBackend::new(url, queue_name, *poll_interval_ms).await?;
            Ok(Some(Box::new(backend)))
        }
        QueueBackendConfig::Sqs {
            queue_url,
            region,
            poll_interval_ms,
            max_messages,
        } => {
            let backend = SqsQueueBackend::new(
                queue_url,
                region,
                *poll_interval_ms,
                *max_messages,
            )
            .await?;
            Ok(Some(Box::new(backend)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_queue_backend_config_default() {
        let config = QueueBackendConfig::default();
        match config {
            QueueBackendConfig::None => {}
            _ => panic!("Default should be None"),
        }
    }

    #[test]
    fn test_queue_backend_config_redis() {
        let config = QueueBackendConfig::Redis {
            url: "redis://localhost:6379".to_string(),
            queue_name: "test_queue".to_string(),
            poll_interval_ms: 1000,
        };
        
        match config {
            QueueBackendConfig::Redis { url, queue_name, poll_interval_ms } => {
                assert_eq!(url, "redis://localhost:6379");
                assert_eq!(queue_name, "test_queue");
                assert_eq!(poll_interval_ms, 1000);
            }
            _ => panic!("Expected Redis config"),
        }
    }

    #[test]
    fn test_queue_backend_config_sqs() {
        let config = QueueBackendConfig::Sqs {
            queue_url: "https://sqs.us-east-1.amazonaws.com/123456789012/test".to_string(),
            region: "us-east-1".to_string(),
            poll_interval_ms: 20000,
            max_messages: Some(10),
        };
        
        match config {
            QueueBackendConfig::Sqs { queue_url, region, poll_interval_ms, max_messages } => {
                assert_eq!(queue_url, "https://sqs.us-east-1.amazonaws.com/123456789012/test");
                assert_eq!(region, "us-east-1");
                assert_eq!(poll_interval_ms, 20000);
                assert_eq!(max_messages, Some(10));
            }
            _ => panic!("Expected SQS config"),
        }
    }
}

