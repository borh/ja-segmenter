"""Run an adapter in a separate interpreter when its binary dependencies require it."""

from importlib.metadata import version
import json
import platform
import sys

from benchmark_segmenters import external_batch, load_external

if __name__ == "__main__":
    model, packages = load_external(sys.argv[1], None)
    docs = [{"input": text} for text in json.load(sys.stdin)]
    external_batch(model, docs)
    print(json.dumps(dict(packages={p: version(p) for p in packages}, python=platform.python_version(),
                          rows=external_batch(model, docs))))
