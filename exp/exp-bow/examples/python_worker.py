#!/usr/bin/env python3
"""Example Python worker for Bow job system."""
import time
import sys
from bow_client import BowClient, deserialize_from_arrow, serialize_to_arrow

def process_task(input_data):
    """Process a task."""
    message = input_data.get("message", "")
    value = input_data.get("value", 0)
    
    # Simulate some work
    time.sleep(0.1)
    
    return {
        "result": f"Processed: {message}",
        "computed": value * 2,
    }

def main():
    client = BowClient("127.0.0.1:6379", ["example_task"])
    print("Python worker connected, waiting for jobs...")
    
    try:
        while True:
            job = client.request_job()
            if job:
                job_id = job["id"]
                task_name = job["task_name"]
                payload = job["payload"]
                
                print(f"Received job: {job_id}")
                
                try:
                    # Deserialize input
                    input_data = deserialize_from_arrow(payload)
                    
                    # Process task
                    output = process_task(input_data)
                    
                    # Serialize result
                    result_payload = serialize_to_arrow(output)
                    
                    # Submit result
                    client.submit_result(job_id, result_payload, status="Completed")
                    print(f"Job {job_id} completed")
                except Exception as e:
                    client.submit_result(job_id, None, error=str(e), status="Failed")
                    print(f"Job {job_id} failed: {e}")
            
            # Send heartbeat
            client.heartbeat()
            time.sleep(1)
    except KeyboardInterrupt:
        print("\nShutting down...")
    finally:
        client.close()

if __name__ == "__main__":
    main()

