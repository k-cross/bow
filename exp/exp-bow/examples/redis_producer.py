#!/usr/bin/env python3
"""Example script to submit jobs to Redis queue for Bow broker to pick up."""
import redis
import bincode  # You'll need a Python bincode library or use pickle/json
import json
import base64

# For this example, we'll use JSON serialization
# In production, you'd want to use the same bincode format as Rust

def submit_job_to_redis(redis_url: str, queue_name: str, task_name: str, payload: dict):
    """Submit a job to Redis queue."""
    r = redis.from_url(redis_url)
    
    # Create a job-like structure
    # In production, this should match the Rust Job struct format
    job = {
        "id": str(uuid.uuid4()),
        "task_name": task_name,
        "payload": json.dumps(payload).encode(),
        "created_at": datetime.utcnow().isoformat(),
        "status": "Pending",
        "retries": 0,
        "max_retries": 3,
        "priority": 0,
    }
    
    # Serialize job (in production, use bincode to match Rust)
    job_data = json.dumps(job).encode()
    
    # Push to Redis list
    r.lpush(queue_name, job_data)
    print(f"Submitted job {job['id']} to Redis queue {queue_name}")

if __name__ == "__main__":
    import uuid
    from datetime import datetime
    
    redis_url = "redis://localhost:6379"
    queue_name = "bow_jobs"
    
    # Submit some example jobs
    for i in range(5):
        submit_job_to_redis(
            redis_url,
            queue_name,
            "example_task",
            {"message": f"Hello from Redis job {i}", "value": i * 10}
        )

