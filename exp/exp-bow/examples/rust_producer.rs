/// Example Rust producer for Bow job system
use bow_client_rust::BowProducer;
use bow_core::job::Job;
use bow_core::message::serialize_to_arrow;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
struct TaskInput {
    message: String,
    value: i32,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let producer = BowProducer::connect("127.0.0.1:6379").await?;
    
    // Submit some jobs
    for i in 0..10 {
        let input = TaskInput {
            message: format!("Hello from job {}", i),
            value: i * 10,
        };
        
        let payload = serialize_to_arrow(&input)?;
        let job = Job::new("example_task".to_string(), payload, 0);
        
        let job_id = producer.submit_job(job).await?;
        println!("Submitted job {}: {}", i, job_id);
        
        tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
    }
    
    println!("All jobs submitted!");
    Ok(())
}

