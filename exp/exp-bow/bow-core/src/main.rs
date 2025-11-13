use bow_core::broker::Broker;
use bow_core::queue_backend::{QueueBackend, QueueBackendConfig, create_queue_backend};
use bow_core::supervisor::Supervisor;
use std::sync::Arc;
use tokio::net::{TcpListener, TcpStream};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tracing::{error, info, warn};
use bow_core::message::{JobMessage, MessageType};
use bow_core::job::JobResult;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    // Load queue backend configuration from environment or use defaults
    let queue_config = load_queue_config()?;
    
    let broker = Arc::new(Broker::new());
    let supervisor = Arc::new(Supervisor::new(broker.clone()));

    // Start supervisor in background
    {
        let supervisor = supervisor.clone();
        tokio::spawn(async move {
            if let Err(e) = supervisor.supervise().await {
                error!("Supervisor error: {}", e);
            }
        });
    }

    // Start queue backend poller if configured
    if let Some(queue_backend) = create_queue_backend(&queue_config).await? {
        let broker = broker.clone();
        tokio::spawn(async move {
            poll_queue_backend(broker, queue_backend).await;
        });
        info!("Queue backend poller started");
    }

    // Start TCP server
    let addr = "127.0.0.1:6379";
    let listener = TcpListener::bind(addr).await?;
    info!("Bow broker listening on {}", addr);

    // Handle incoming connections
    loop {
        let (stream, peer_addr) = listener.accept().await?;
        info!("New connection from {}", peer_addr);
        
        let broker = broker.clone();
        tokio::spawn(async move {
            if let Err(e) = handle_client(stream, broker).await {
                error!("Error handling client: {}", e);
            }
        });
    }
}

/// Load queue backend configuration from environment variables
fn load_queue_config() -> anyhow::Result<QueueBackendConfig> {
    // Check for Redis configuration
    if let (Ok(url), Ok(queue_name)) = (
        std::env::var("BOW_REDIS_URL"),
        std::env::var("BOW_REDIS_QUEUE"),
    ) {
        let poll_interval = std::env::var("BOW_REDIS_POLL_INTERVAL_MS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1000);
        
        return Ok(QueueBackendConfig::Redis {
            url,
            queue_name,
            poll_interval_ms: poll_interval,
        });
    }
    
    // Check for SQS configuration
    if let (Ok(queue_url), Ok(region)) = (
        std::env::var("BOW_SQS_QUEUE_URL"),
        std::env::var("BOW_SQS_REGION"),
    ) {
        let poll_interval = std::env::var("BOW_SQS_POLL_INTERVAL_MS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(20000);
        
        let max_messages = std::env::var("BOW_SQS_MAX_MESSAGES")
            .ok()
            .and_then(|s| s.parse().ok());
        
        return Ok(QueueBackendConfig::Sqs {
            queue_url,
            region,
            poll_interval_ms: poll_interval,
            max_messages,
        });
    }
    
    // Default to no external queue
    Ok(QueueBackendConfig::None)
}

/// Poll queue backend and submit jobs to broker
async fn poll_queue_backend(broker: Arc<Broker>, queue_backend: Box<dyn QueueBackend>) {
    loop {
        match queue_backend.poll_jobs().await {
            Ok(jobs) => {
                for job in jobs {
                    match broker.submit_job(job).await {
                        Ok(_job_id) => {
                            info!("Submitted job from queue backend");
                            // Acknowledge job after successful submission
                            if let Err(e) = queue_backend.acknowledge_job(&_job_id.to_string()).await {
                                warn!("Failed to acknowledge job {}: {}", _job_id, e);
                            }
                        }
                        Err(e) => {
                            error!("Failed to submit job from queue backend: {}", e);
                            // Optionally requeue the job
                        }
                    }
                }
            }
            Err(e) => {
                error!("Error polling queue backend: {}", e);
                tokio::time::sleep(tokio::time::Duration::from_secs(5)).await;
            }
        }
    }
}

async fn handle_client(mut stream: TcpStream, broker: Arc<Broker>) -> anyhow::Result<()> {
    loop {
        // Read message length
        let len = match stream.read_u64().await {
            Ok(len) => len,
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                info!("Client disconnected");
                break;
            }
            Err(e) => return Err(e.into()),
        };

        // Read message data
        let mut buffer = vec![0u8; len as usize];
        stream.read_exact(&mut buffer).await?;

        // Parse message
        let message = JobMessage::from_arrow_bytes(&buffer)?;

        // Handle message
        let response = match message.message_type {
            MessageType::JobSubmit => {
                if let (Some(job_id), Some(task_name), Some(payload)) =
                    (message.job_id, message.task_name, message.payload)
                {
                    let job = bow_core::job::Job {
                        id: job_id,
                        task_name,
                        payload,
                        created_at: chrono::Utc::now(),
                        status: bow_core::job::JobStatus::Pending,
                        retries: 0,
                        max_retries: 3,
                        priority: 0,
                    };
                    broker.submit_job(job).await?;
                    
                    // Send acknowledgment
                    JobMessage {
                        message_type: MessageType::JobAck,
                        job_id: Some(job_id),
                        task_name: None,
                        payload: None,
                        result: None,
                        error: None,
                        status: None,
                    }
                } else {
                    continue;
                }
            }
            MessageType::JobRequest => {
                // Extract worker_id from connection context (simplified - in production use proper auth)
                let worker_id = uuid::Uuid::new_v4(); // TODO: Extract from message/auth
                let job_msg = broker.request_job(worker_id, message.task_name).await?;
                
                if let Some(job_msg) = job_msg {
                    job_msg
                } else {
                    // No job available
                    JobMessage::request_job(None)
                }
            }
            MessageType::JobResult => {
                if let (Some(job_id), status, result, error) = (
                    message.job_id,
                    message.status,
                    message.result,
                    message.error,
                ) {
                    let job_result = JobResult {
                        job_id,
                        status: status.unwrap_or(bow_core::job::JobStatus::Completed),
                        result,
                        error,
                        completed_at: chrono::Utc::now(),
                    };
                    broker.submit_result(job_result).await?;
                }
                continue; // No response needed
            }
            MessageType::Heartbeat => {
                // Update heartbeat (worker_id would come from auth in production)
                let worker_id = uuid::Uuid::new_v4(); // TODO: Extract from message/auth
                broker.update_heartbeat(worker_id).await?;
                continue; // No response needed
            }
            MessageType::WorkerRegister => {
                // Extract task names from payload
                let task_names: Vec<String> = if let Some(payload) = message.payload {
                    bow_core::message::deserialize_from_arrow(&payload)?
                } else {
                    Vec::new()
                };
                let worker_id = uuid::Uuid::new_v4(); // TODO: Extract from message/auth
                broker.register_worker(worker_id, task_names).await?;
                continue; // No response needed
            }
            _ => continue,
        };

        // Send response
        let response_data = response.to_arrow_bytes()?;
        let response_len = response_data.len() as u64;
        stream.write_u64(response_len).await?;
        stream.write_all(&response_data).await?;
        stream.flush().await?;
    }

    Ok(())
}

