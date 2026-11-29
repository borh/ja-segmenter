"""Load one Python adapter and process a JSON array of documents in a fresh interpreter."""

import json
import platform
import sys
from importlib.metadata import version
from pathlib import Path

from benchmark_segmenters import external_batch, load_external

if __name__ == "__main__":
    model, packages = load_external(sys.argv[1], Path(sys.argv[2]) if len(sys.argv) > 2 else None)
    docs = [{"input": text} for text in json.load(sys.stdin)]
    external_batch(model, docs)
    print(json.dumps({"packages": {p: version(p) for p in packages}, "python": platform.python_version(),
                          "rows": external_batch(model, docs)}))
