"""Job submission validation.

Limits mirror shared-contracts/jobs/job-request.schema.json. All checks
run server-side; the orchestrator re-validates before provisioning.
"""

from rest_framework import serializers

from apps.workloads.algorithms import ALGORITHMS


def validate_job_payload(data, limits):
    """Validate a raw submission dict. Returns cleaned data or raises."""
    errors = {}
    name = data.get("name")
    if not isinstance(name, str) or not name.strip() or len(name) > 128:
        errors["name"] = "Name is required and must be at most 128 characters."

    algorithm = data.get("algorithm")
    algo = ALGORITHMS.get(algorithm) if isinstance(algorithm, str) else None
    if algo is None:
        errors["algorithm"] = (
            f"Unknown algorithm. Supported: {', '.join(sorted(ALGORITHMS))}."
        )
    elif not algo["available"]:
        errors["algorithm"] = (
            f"{algorithm} is not available yet: {algo['unavailable_reason']}"
        )

    parameters = data.get("parameters")
    if not isinstance(parameters, dict):
        errors["parameters"] = "Parameters must be an object."
        parameters = {}
    elif algo is not None and algo["available"]:
        for field in algo["required_parameters"]:
            if field not in parameters:
                errors[f"parameters.{field}"] = f"{field} is required."
        samples = parameters.get("samples")
        if samples is not None and (
            not isinstance(samples, int) or isinstance(samples, bool)
            or samples < 1 or samples > limits["MAX_SAMPLES"]
        ):
            errors["parameters.samples"] = (
                f"samples must be an integer between 1 and {limits['MAX_SAMPLES']}."
            )
        seed = parameters.get("seed")
        if seed is not None and (
            not isinstance(seed, int) or isinstance(seed, bool) or seed < 0
        ):
            errors["parameters.seed"] = "seed must be a non-negative integer."

    execution = data.get("execution")
    if not isinstance(execution, dict):
        errors["execution"] = "Execution must be an object."
        execution = {}
    else:
        mode = execution.get("mode")
        if mode not in ("SEQUENTIAL", "MULTITHREADED", "DISTRIBUTED"):
            errors["execution.mode"] = (
                "mode must be SEQUENTIAL, MULTITHREADED, or DISTRIBUTED."
            )
        workers = execution.get("workers")
        if not isinstance(workers, int) or isinstance(workers, bool) or not (
            1 <= workers <= limits["MAX_WORKERS"]
        ):
            errors["execution.workers"] = (
                f"workers must be an integer between 1 and {limits['MAX_WORKERS']}."
            )
        threads = execution.get("threadsPerWorker")
        if not isinstance(threads, int) or isinstance(threads, bool) or not (
            1 <= threads <= limits["MAX_THREADS_PER_WORKER"]
        ):
            errors["execution.threadsPerWorker"] = (
                "threadsPerWorker must be an integer between 1 and "
                f"{limits['MAX_THREADS_PER_WORKER']}."
            )
        if mode == "SEQUENTIAL" and workers != 1:
            errors["execution.workers"] = "SEQUENTIAL mode requires workers = 1."
        if mode == "SEQUENTIAL" and threads != 1:
            errors["execution.threadsPerWorker"] = (
                "SEQUENTIAL mode requires threadsPerWorker = 1."
            )
        if mode == "MULTITHREADED" and workers != 1:
            errors["execution.workers"] = "MULTITHREADED mode requires workers = 1."
        for field, limit_key, label in (
            ("cpuRequestMillicores", "MAX_CPU_REQUEST_MILLICORES", "cpuRequestMillicores"),
            ("cpuLimitMillicores", "MAX_CPU_LIMIT_MILLICORES", "cpuLimitMillicores"),
            ("memoryRequestMiB", "MAX_MEMORY_REQUEST_MIB", "memoryRequestMiB"),
            ("memoryLimitMiB", "MAX_MEMORY_LIMIT_MIB", "memoryLimitMiB"),
        ):
            value = execution.get(field)
            if not isinstance(value, int) or isinstance(value, bool):
                errors[f"execution.{field}"] = f"{label} is required and must be an integer."
            elif value < 10 or value > limits[limit_key]:
                errors[f"execution.{field}"] = (
                    f"{label} must be between 10 and {limits[limit_key]}."
                )
        cpu_req = execution.get("cpuRequestMillicores")
        cpu_lim = execution.get("cpuLimitMillicores")
        if isinstance(cpu_req, int) and isinstance(cpu_lim, int) and cpu_lim < cpu_req:
            errors["execution.cpuLimitMillicores"] = (
                "cpuLimitMillicores must be >= cpuRequestMillicores."
            )
        mem_req = execution.get("memoryRequestMiB")
        mem_lim = execution.get("memoryLimitMiB")
        if isinstance(mem_req, int) and isinstance(mem_lim, int) and mem_lim < mem_req:
            errors["execution.memoryLimitMiB"] = (
                "memoryLimitMiB must be >= memoryRequestMiB."
            )
        retries = execution.get("maxRetries")
        if not isinstance(retries, int) or isinstance(retries, bool) or not (
            0 <= retries <= limits["MAX_RETRIES"]
        ):
            errors["execution.maxRetries"] = (
                f"maxRetries must be an integer between 0 and {limits['MAX_RETRIES']}."
            )
        timeout = execution.get("timeoutSeconds")
        if not isinstance(timeout, int) or isinstance(timeout, bool) or not (
            10 <= timeout <= limits["MAX_TIMEOUT_SECONDS"]
        ):
            errors["execution.timeoutSeconds"] = (
                "timeoutSeconds must be an integer between 10 and "
                f"{limits['MAX_TIMEOUT_SECONDS']}."
            )

    if errors:
        raise serializers.ValidationError(errors)
    return {
        "name": name.strip(),
        "algorithm": algorithm,
        "parameters": parameters,
        "execution": execution,
    }
