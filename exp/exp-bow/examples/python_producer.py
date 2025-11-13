#!/usr/bin/env python3
"""Example Python producer for Bow job system."""
from bow_client import BowProducer, serialize_to_arrow
import time

def main():
    producer = BowProducer("127.0.0.1:6379")
    
    # Submit some jobs
    for i in range(10):
        input_data = {
            "message": f"Hello from job {i}",
            "value": i * 10,
        }
        
        payload = serialize_to_arrow(input_data)
        job_id = producer.submit_job("example_task", payload, priority=0)
        print(f"Submitted job {i}: {job_id}")
        
        time.sleep(0.1)
    
    print("All jobs submitted!")
    producer.close()

if __name__ == "__main__":
    main()

