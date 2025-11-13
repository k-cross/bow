use bow_core::job::{Job, JobResult, JobStatus};
use bow_core::message::{serialize_to_arrow, JobMessage, MessageType};
use std::sync::Arc;
use tokio::net::TcpStream as AsyncTcpStream;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tracing::{debug, info};
use uuid::Uuid;

/// Client for interacting with the Bow job system
pub struct BowClient {
    stream: Arc<tokio::sync::Mutex<AsyncTcpStream>>,
    worker_id: Uuid,
    task_names: Vec<String>,
}

impl BowClient {
    /// Connect to the Bow broker
    pub async fn connect(addr: &str, task_names: Vec<String>) -> anyhow::Result<Self> {
        let stream = AsyncTcpStream::connect(addr).await?;
        let worker_id = Uuid::new_v4();
        
        let client = Self {
            stream: Arc::new(tokio::sync::Mutex::new(stream)),
            worker_id,
            task_names: task_names.clone(),
        };
        
        // Register with broker
        let register_msg = JobMessage {
            message_type: MessageType::WorkerRegister,
            job_id: None,
            task_name: None,
            payload: Some(serialize_to_arrow(&task_names)?),
            result: None,
            error: None,
            status: None,
        };
        
        client.send_message(&register_msg).await?;
        info!("Connected to broker as worker {}", worker_id);
        
        Ok(client)
    }

    /// Request a job from the broker
    pub async fn request_job(&self, task_name: Option<String>) -> anyhow::Result<Option<Job>> {
        let msg = JobMessage::request_job(task_name);
        self.send_message(&msg).await?;
        
        let response = self.receive_message().await?;
        
        match response.message_type {
            MessageType::JobSubmit => {
                if let (Some(job_id), Some(task_name), Some(payload)) =
                    (response.job_id, response.task_name, response.payload)
                {
                    let job = Job {
                        id: job_id,
                        task_name,
                        payload,
                        created_at: chrono::Utc::now(),
                        status: JobStatus::Running,
                        retries: 0,
                        max_retries: 3,
                        priority: 0,
                    };
                    Ok(Some(job))
                } else {
                    Ok(None)
                }
            }
            _ => Ok(None),
        }
    }

    /// Submit a job result
    pub async fn submit_result(&self, result: JobResult) -> anyhow::Result<()> {
        let msg = JobMessage::job_result(result);
        self.send_message(&msg).await?;
        Ok(())
    }

    /// Send heartbeat to broker
    pub async fn heartbeat(&self) -> anyhow::Result<()> {
        let msg = JobMessage {
            message_type: MessageType::Heartbeat,
            job_id: None,
            task_name: None,
            payload: None,
            result: None,
            error: None,
            status: None,
        };
        self.send_message(&msg).await?;
        Ok(())
    }

    async fn send_message(&self, message: &JobMessage) -> anyhow::Result<()> {
        let data = message.to_arrow_bytes()?;
        let len = data.len() as u64;
        
        let mut stream = self.stream.lock().await;
        stream.write_u64(len).await?;
        stream.write_all(&data).await?;
        stream.flush().await?;
        
        debug!("Sent message: {:?}", message.message_type);
        Ok(())
    }

    async fn receive_message(&self) -> anyhow::Result<JobMessage> {
        let mut stream = self.stream.lock().await;
        let len = stream.read_u64().await?;
        
        let mut buffer = vec![0u8; len as usize];
        stream.read_exact(&mut buffer).await?;
        
        let message = JobMessage::from_arrow_bytes(&buffer)?;
        debug!("Received message: {:?}", message.message_type);
        Ok(message)
    }
}

/// Client for submitting jobs (producer)
pub struct BowProducer {
    stream: Arc<tokio::sync::Mutex<AsyncTcpStream>>,
}

impl BowProducer {
    /// Connect to the Bow broker as a producer
    pub async fn connect(addr: &str) -> anyhow::Result<Self> {
        let stream = AsyncTcpStream::connect(addr).await?;
        Ok(Self {
            stream: Arc::new(tokio::sync::Mutex::new(stream)),
        })
    }

    /// Submit a job
    pub async fn submit_job(&self, job: Job) -> anyhow::Result<Uuid> {
        let msg = JobMessage::submit_job(&job);
        self.send_message(&msg).await?;
        
        // Wait for acknowledgment
        let response = self.receive_message().await?;
        match response.message_type {
            MessageType::JobAck => {
                if let Some(job_id) = response.job_id {
                    Ok(job_id)
                } else {
                    anyhow::bail!("Received ack without job_id")
                }
            }
            _ => anyhow::bail!("Unexpected response type"),
        }
    }

    async fn send_message(&self, message: &JobMessage) -> anyhow::Result<()> {
        let data = message.to_arrow_bytes()?;
        let len = data.len() as u64;
        
        let mut stream = self.stream.lock().await;
        stream.write_u64(len).await?;
        stream.write_all(&data).await?;
        stream.flush().await?;
        Ok(())
    }

    async fn receive_message(&self) -> anyhow::Result<JobMessage> {
        let mut stream = self.stream.lock().await;
        let len = stream.read_u64().await?;
        
        let mut buffer = vec![0u8; len as usize];
        stream.read_exact(&mut buffer).await?;
        
        JobMessage::from_arrow_bytes(&buffer)
    }
}

