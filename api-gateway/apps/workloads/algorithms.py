"""Algorithm registry: what the platform can execute.

MONTE_CARLO_PI is the mandatory workload. MANDELBROT is a secondary
workload that ships only once the Monte Carlo pipeline is stable — it
is listed with available=false so the frontend can show it honestly
instead of pretending it runs.
"""

ALGORITHMS = {
    "MONTE_CARLO_PI": {
        "id": "MONTE_CARLO_PI",
        "name": "Monte Carlo Pi Estimation",
        "description": (
            "Estimate pi by sampling uniform points in a unit square and "
            "counting those inside the quarter circle. Supports sequential, "
            "OpenMP multithreaded, and Kubernetes-distributed execution."
        ),
        "available": True,
        "unavailable_reason": "",
        "required_parameters": ["samples", "seed"],
        "parameter_schema": {
            "samples": {"type": "integer", "minimum": 1, "maximum": 1000000000},
            "seed": {"type": "integer", "minimum": 0},
        },
        "modes": ["SEQUENTIAL", "MULTITHREADED", "DISTRIBUTED"],
    },
    "MANDELBROT": {
        "id": "MANDELBROT",
        "name": "Mandelbrot Fractal Rendering",
        "description": (
            "Render the Mandelbrot set by partitioning the image into tiles "
            "and computing them in parallel across workers."
        ),
        "available": False,
        "unavailable_reason": (
            "Mandelbrot ships after the Monte Carlo pipeline is stable."
        ),
        "required_parameters": ["width", "height", "maxIterations"],
        "parameter_schema": {
            "width": {"type": "integer", "minimum": 16, "maximum": 4096},
            "height": {"type": "integer", "minimum": 16, "maximum": 4096},
            "maxIterations": {"type": "integer", "minimum": 1, "maximum": 10000},
        },
        "modes": ["MULTITHREADED", "DISTRIBUTED"],
    },
}
