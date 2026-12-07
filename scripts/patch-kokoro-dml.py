"""Rewrite Kokoro's depthwise ConvTranspose nodes so ONNX Runtime's DirectML provider can run the model.

DirectML rejects these nodes (E_INVALIDARG, 80070057): ConvTranspose with group == channels,
kernel 3, stride 2, pads 1/1, output_padding 1. Each one becomes zero-insertion upsampling
(Unsqueeze -> Mul by 0 -> Concat on a new last axis -> Reshape to [N, C, 2L]) followed by a
depthwise Conv with the kernel flipped and pads 1/1. For exactly that shape the output is identical:
scripts/compare-kokoro.py checks it on the CPU.

The result is published as models/kokoro/kokoro-v1.0-dml.onnx (Release modelos-amd-v1); its size and
sha256 are pinned in crates/engine/src/setup/manifest.rs.

usage: python -I patch-kokoro-dml.py <kokoro-v1.0.onnx> <kokoro-v1.0-dml.onnx>
"""
import sys
import types

import numpy as np

# The onnx package imports ml_dtypes (bfloat16 and friends) at load time, and the dev venv does not
# have it. Kokoro uses none of those types, so a stub that answers float32 lets onnx import.
# numpy_helper does use ml_dtypes for real, so this script converts tensors by hand instead.
stub = types.ModuleType("ml_dtypes")
stub.__getattr__ = lambda name: np.float32
sys.modules["ml_dtypes"] = stub

import onnx  # noqa: E402
from onnx import helper  # noqa: E402


def floats(t):
    """float32 initializer -> numpy array."""
    assert t.data_type == onnx.TensorProto.FLOAT
    data = np.frombuffer(t.raw_data, np.float32) if t.raw_data else np.array(t.float_data, np.float32)
    return data.reshape(tuple(t.dims))


def tensor(name, array):
    kind = onnx.TensorProto.FLOAT if array.dtype == np.float32 else onnx.TensorProto.INT64
    return helper.make_tensor(name, kind, array.shape, array.tobytes(), raw=True)


def is_depthwise_upsample(n, attrs, inits):
    return (
        n.op_type == "ConvTranspose"
        and attrs.get("kernel_shape") == [3]
        and attrs.get("strides") == [2]
        and attrs.get("pads") == [1, 1]
        and attrs.get("output_padding") == [1]
        and n.input[1] in inits
        and attrs.get("group", 1) == inits[n.input[1]].dims[0]
        and inits[n.input[1]].dims[1] == 1
    )


def main(src, dst):
    model = onnx.load(src)
    g = model.graph
    inits = {i.name: i for i in g.initializer}

    # Node and initializer names keep the "spike_" prefix: renaming them would change the
    # published file's bytes, and so its pinned sha256.
    g.initializer.extend([
        tensor("spike_zero", np.zeros((), np.float32)),
        tensor("spike_axis3", np.array([3], np.int64)),
        tensor("spike_shape_nc_flat", np.array([0, 0, -1], np.int64)),
    ])

    new_nodes = []
    patched = 0
    for n in g.node:
        attrs = {a.name: helper.get_attribute_value(a) for a in n.attribute}
        if not is_depthwise_upsample(n, attrs, inits):
            new_nodes.append(n)
            continue
        x, w_name = n.input[0], n.input[1]
        bias = n.input[2] if len(n.input) > 2 else ""
        p = n.name
        flipped = tensor(f"{p}/spike_w_flipped", np.ascontiguousarray(floats(inits[w_name])[:, :, ::-1]))
        g.initializer.append(flipped)
        # [N,C,L] -> [N,C,L,1] -> with zeros [N,C,L,2] -> [N,C,2L] = x0,0,x1,0,...,x(L-1),0
        new_nodes += [
            helper.make_node("Unsqueeze", [x, "spike_axis3"], [f"{p}/spike_u"], name=f"{p}/spike_unsqueeze"),
            helper.make_node("Mul", [f"{p}/spike_u", "spike_zero"], [f"{p}/spike_z"], name=f"{p}/spike_zeros"),
            helper.make_node("Concat", [f"{p}/spike_u", f"{p}/spike_z"], [f"{p}/spike_c"], name=f"{p}/spike_concat", axis=3),
            helper.make_node("Reshape", [f"{p}/spike_c", "spike_shape_nc_flat"], [f"{p}/spike_up"], name=f"{p}/spike_reshape"),
            helper.make_node(
                "Conv",
                [f"{p}/spike_up", flipped.name] + ([bias] if bias else []),
                list(n.output),
                name=f"{p}/spike_conv",
                group=attrs["group"],
                kernel_shape=[3],
                pads=[1, 1],
                strides=[1],
                dilations=[1],
            ),
        ]
        patched += 1

    del g.node[:]
    g.node.extend(new_nodes)
    onnx.checker.check_model(model)
    onnx.save(model, dst)
    print(f"patched {patched} node(s) -> {dst}")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
