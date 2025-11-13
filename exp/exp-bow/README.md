# Bow - Cross-Language Job System

Bow is a Celery-like distributed job queue system written in Rust, designed for zero-cost data passing across languages using Apache Arrow.

## Features

- **Zero-cost data passing**: Uses Apache Arrow for efficient serialization across languages
- **Multi-language support**: Workers can be written in any language (Python, Rust, etc.)
- **Process supervision**: Automatically monitors and restarts worker processes
- **Priority queues**: Jobs can be prioritized for execution
- **Retry logic**: Automatic retry with configurable limits
- **Arrow-based messaging**: All job data is serialized using Arrow IPC format
- **Queue backends**: Receive jobs from external queue systems (Redis, AWS SQS)

## Architecture

```
┌──────────┐  ┌──────────┐
│  Redis   │  │   SQS    │  ← External queue backends
└────┬─────┘  └────┬─────┘
     │             │
     └──────┬───────┘
            │
     ┌──────▼──────┐
     │   Broker    │  ← Main coordinator (Rust)
     │  (bow-core) │
     └──────┬──────┘
            │ Arrow IPC over TCP
            │
        ┌───┴───┐
        │       │
    ┌───▼──┐ ┌──▼───┐
    │Worker│ │Worker│  ← Can be any language
    │(Rust)│ │(Python)│
    └──────┘ └───────┘
```

## Components

- **bow-core**: Core broker and supervisor system
- **bow-client-rust**: Rust client library for workers and producers
- **bow-client-python**: Python client library for workers and producers

## Quick Start

### 1. Start the Broker

```bash
cd bow-core
cargo run
```

The broker will listen on `127.0.0.1:6379` by default.

#### Using Redis Queue Backend

To receive jobs from Redis:

```bash
export BOW_REDIS_URL="redis://localhost:6379"
export BOW_REDIS_QUEUE="bow_jobs"
export BOW_REDIS_POLL_INTERVAL_MS=1000
cargo run
```

#### Using AWS SQS Queue Backend

To receive jobs from AWS SQS:

```bash
export BOW_SQS_QUEUE_URL="https://sqs.us-east-1.amazonaws.com/123456789012/my-queue"
export BOW_SQS_REGION="us-east-1"
export BOW_SQS_POLL_INTERVAL_MS=20000
export BOW_SQS_MAX_MESSAGES=10  # Optional, default is 10
cargo run
```

Note: AWS credentials should be configured via environment variables, AWS credentials file, or IAM role.

### 2. Create a Worker (Rust)

```rust
use bow_client_rust::{BowClient, extract_input, serialize_to_arrow};
use bow_core::job::{Job, JobResult, JobStatus};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = BowClient::connect("127.0.0.1:6379", vec!["my_task".to_string()]).await?;
    
    loop {
        if let Some(job) = client.request_job(None).await? {
            // Process job
            let input: MyInput = extract_input(&job)?;
            let output = process_task(input)?;
            
            // Submit result
            let result = JobResult {
                job_id: job.id,
                status: JobStatus::Completed,
                result: Some(serialize_to_arrow(&output)?),
                error: None,
                completed_at: chrono::Utc::now(),
            };
            client.submit_result(result).await?;
        }
        
        tokio::time::sleep(tokio::time::Duration::from_secs(1)).await;
    }
}
```

### 3. Submit Jobs (Python)

```python
from bow_client import BowProducer, serialize_to_arrow

producer = BowProducer("127.0.0.1:6379")

# Submit a job
payload = serialize_to_arrow({"data": "hello"})
job_id = producer.submit_job("my_task", payload, priority=0)
print(f"Submitted job: {job_id}")
```

## Arrow Data Format

All job payloads and results are serialized using Apache Arrow IPC format. This provides:

- **Zero-copy reads**: Data can be read without deserialization
- **Language-agnostic**: Same format works across Rust, Python, Java, etc.
- **Efficient**: Columnar format optimized for analytics workloads

## Queue Backends

Bow can receive jobs from external queue systems, allowing integration with existing infrastructure:

### Redis

The broker polls a Redis list for new jobs using `BLPOP` (blocking pop). Jobs are removed from Redis when successfully submitted to the broker.

**Configuration:**
- `BOW_REDIS_URL`: Redis connection URL (e.g., `redis://localhost:6379`)
- `BOW_REDIS_QUEUE`: Name of the Redis list/queue
- `BOW_REDIS_POLL_INTERVAL_MS`: Polling interval in milliseconds (default: 1000)

### AWS SQS

The broker polls an SQS queue for messages. Messages are deleted from SQS after successful submission to the broker.

**Configuration:**
- `BOW_SQS_QUEUE_URL`: Full SQS queue URL
- `BOW_SQS_REGION`: AWS region (e.g., `us-east-1`)
- `BOW_SQS_POLL_INTERVAL_MS`: Long polling interval in milliseconds (default: 20000)
- `BOW_SQS_MAX_MESSAGES`: Maximum messages per poll (optional, default: 10)

**AWS Credentials:** Configure via environment variables, `~/.aws/credentials`, or IAM role.

### Job Format

Jobs submitted to queue backends should be serialized using bincode (for Rust compatibility) or a compatible format. The job structure should match the `Job` struct in `bow-core`.

## Worker Supervision

The supervisor automatically:
- Monitors worker process health
- Restarts failed workers (with configurable limits)
- Re-queues jobs from crashed workers
- Tracks worker heartbeats

## License

MIT OR Apache-2.0

