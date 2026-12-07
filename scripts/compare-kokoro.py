"""Run the original and the DirectML-ready Kokoro (scripts/patch-kokoro-dml.py) on the CPU with the same
input and print the largest difference between their outputs. Expected: max |diff|: 0.0.

usage: python -I compare-kokoro.py <kokoro-v1.0.onnx> <kokoro-v1.0-dml.onnx>
"""
import sys

import numpy as np
import onnxruntime as ort


def feeds(sess, rng):
    out = {}
    for i in sess.get_inputs():
        if "int64" in i.type:
            out[i.name] = np.concatenate([[0], rng.integers(1, 170, 40), [0]]).astype(np.int64)[None, :]
        elif i.name == "speed":
            out[i.name] = np.array([1.0], np.float32)
        else:
            out[i.name] = (rng.standard_normal((1, 256)) * 0.3).astype(np.float32)
    return out


def main(orig, patched):
    a = ort.InferenceSession(orig, providers=["CPUExecutionProvider"])
    b = ort.InferenceSession(patched, providers=["CPUExecutionProvider"])
    f = feeds(a, np.random.default_rng(7))
    ya = a.run(None, f)[0]
    yb = b.run(None, f)[0]
    print("shapes:", ya.shape, yb.shape)
    print("max |diff|:", float(np.max(np.abs(ya - yb))), " max |orig|:", float(np.max(np.abs(ya))))


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
