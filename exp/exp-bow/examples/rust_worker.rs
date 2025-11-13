/// Example Rust worker for Bow job system
use bow_client_rust::{BowClient, extract_input};
use bow_core::job::{JobResult, JobStatus};
use bow_core::message::serialize_to_arrow;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
struct TaskInput {
    message: String,
    value: i32,
}

#[derive(Debug, Serialize, Deserialize)]
struct TaskOutput {
    result: String,
    computed: i32,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let client = BowClient::connect("127.0.0.1:6379", vec!["example_task".to_string()]).await?;
    
    println!("Rust worker connected, waiting for jobs...");
    
    loop {
        if let Some(job) = client.request_job(None).await? {
            println!("Received job: {}", job.id);
            
            match process_job(&job).await {
                Ok(output) => {
                    let result = JobResult {
                        job_id: job.id,
                        status: JobStatus::Completed,
                        result: Some(serialize_to_arrow(&output)?),
                        error: None,
                        completed_at: chrono::Utc::now(),
                    };
                    client.submit_result(result).await?;
                    println!("Job {} completed", job.id);
                }
                Err(e) => {
                    let result = JobResult {
                        job_id: job.id,
                        status: JobStatus::Failed,
                        result: None,
                        error: Some(e.to_string()),
                        completed_at: chrono::Utc::now(),
                    };
                    client.submit_result(result).await?;
                    eprintln!("Job {} failed: {}", job.id, e);
                }
            }
        }
        
        // Send heartbeat
        client.heartbeat().await?;
        
        tokio::time::sleep(tokio::time::Duration::from_secs(1)).await;
    }
}

async fn process_job(job: &bow_core::job::Job) -> anyhow::Result<TaskOutput> {
    let input: TaskInput = extract_input(job)?;
    
    // Simulate some work
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
    
    Ok(TaskOutput {
        result: format!("Processed: {}", input.message),
        computed: input.value * 2,
    })
}

