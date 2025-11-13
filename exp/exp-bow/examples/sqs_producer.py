#!/usr/bin/env python3
"""Example script to submit jobs to AWS SQS for Bow broker to pick up."""
import boto3
import json
import base64
import uuid
from datetime import datetime

def submit_job_to_sqs(queue_url: str, task_name: str, payload: dict):
    """Submit a job to SQS queue."""
    sqs = boto3.client('sqs')
    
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
    
    # Base64 encode for SQS message body
    message_body = base64.b64encode(job_data).decode('utf-8')
    
    # Send to SQS
    response = sqs.send_message(
        QueueUrl=queue_url,
        MessageBody=message_body
    )
    
    print(f"Submitted job {job['id']} to SQS queue: {response['MessageId']}")

if __name__ == "__main__":
    queue_url = "https://sqs.us-east-1.amazonaws.com/123456789012/my-queue"
    
    # Submit some example jobs
    for i in range(5):
        submit_job_to_sqs(
            queue_url,
            "example_task",
            {"message": f"Hello from SQS job {i}", "value": i * 10}
        )

