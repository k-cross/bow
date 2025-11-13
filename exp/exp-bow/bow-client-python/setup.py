from setuptools import setup, find_packages

setup(
    name="bow-client",
    version="0.1.0",
    description="Python client for Bow job system",
    author="Your Name",
    author_email="you@example.com",
    packages=find_packages(),
    install_requires=[
        "pyarrow>=14.0.0",
        "uuid",
    ],
    python_requires=">=3.8",
)

