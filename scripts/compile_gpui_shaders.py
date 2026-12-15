"""Compile GPUI's HLSL shaders without the Windows SDK's fxc.exe.

Uses the D3DCompiler API from the system d3dcompiler_47.dll. The resulting
.cso files can be consumed by gpui_renderer_d3d11 via GPUI_SHADERS_DIR.
"""

from __future__ import annotations

import ctypes
import json
import subprocess
import sys
from pathlib import Path

MODULES = [
    "quad",
    "opaque_quad",
    "shadow",
    "path_tile",
    "underline",
    "monochrome_sprite",
    "subpixel_sprite",
    "polychrome_sprite",
]
STAGES = [("vertex", "vs"), ("fragment", "ps")]

D3DCOMPILE_ENABLE_STRICTNESS = 1 << 11
D3DCOMPILE_OPTIMIZATION_LEVEL3 = 1 << 15


def com_method(ptr: int, index: int, restype, *argtypes):
    vtable = ctypes.cast(ptr, ctypes.POINTER(ctypes.POINTER(ctypes.c_void_p))).contents
    return ctypes.WINFUNCTYPE(restype, ctypes.c_void_p, *argtypes)(vtable[index])


def main() -> int:
    root = Path(__file__).resolve().parent.parent
    shader = root / "vendor" / "gpui-d3d11-src" / "gpui_renderer_d3d11-0.3.0" / "src" / "shaders.hlsl"
    if not shader.exists():
        metadata = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--locked", "--format-version", "1"], cwd=root
        ))
        for package in metadata["packages"]:
            if package["name"] == "gpui_renderer_d3d11" and package["version"] == "0.3.0":
                shader = Path(package["manifest_path"]).parent / "src" / "shaders.hlsl"
                break
    out_dir = root / "vendor" / "shaders"
    if not shader.exists():
        print(f"shader source not found: {shader}", file=sys.stderr)
        return 1
    out_dir.mkdir(parents=True, exist_ok=True)
    src = shader.read_bytes()

    dll = ctypes.WinDLL("d3dcompiler_47.dll")
    compile_fn = dll.D3DCompile
    compile_fn.restype = ctypes.c_int32
    compile_fn.argtypes = [
        ctypes.c_void_p,
        ctypes.c_size_t,
        ctypes.c_char_p,
        ctypes.c_void_p,
        ctypes.c_void_p,
        ctypes.c_char_p,
        ctypes.c_char_p,
        ctypes.c_uint,
        ctypes.c_uint,
        ctypes.POINTER(ctypes.c_void_p),
        ctypes.POINTER(ctypes.c_void_p),
    ]

    failures = 0
    flags = D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL3
    for module in MODULES:
        for stage, profile_prefix in STAGES:
            entry = f"{module}_{stage}".encode()
            target = f"{profile_prefix}_4_1".encode()
            blob = ctypes.c_void_p()
            errors = ctypes.c_void_p()
            hr = compile_fn(
                src,
                len(src),
                str(shader).encode(),
                None,
                None,
                entry,
                target,
                flags,
                0,
                ctypes.byref(blob),
                ctypes.byref(errors),
            )
            if hr < 0:
                failures += 1
                message = ""
                if errors.value:
                    get_buffer = com_method(errors.value, 3, ctypes.c_void_p)
                    get_size = com_method(errors.value, 4, ctypes.c_size_t)
                    release = com_method(errors.value, 2, ctypes.c_ulong)
                    message = ctypes.string_at(
                        get_buffer(errors.value), get_size(errors.value)
                    ).decode("utf-8", "replace")
                    release(errors.value)
                print(
                    f"FAILED {entry.decode()} ({target.decode()}): 0x{hr & 0xFFFFFFFF:08x}\n{message}",
                    file=sys.stderr,
                )
                continue
            if errors.value:
                release = com_method(errors.value, 2, ctypes.c_ulong)
                release(errors.value)
            get_buffer = com_method(blob.value, 3, ctypes.c_void_p)
            get_size = com_method(blob.value, 4, ctypes.c_size_t)
            release = com_method(blob.value, 2, ctypes.c_ulong)
            data = ctypes.string_at(get_buffer(blob.value), get_size(blob.value))
            release(blob.value)
            output = out_dir / f"{module}_{profile_prefix}.cso"
            output.write_bytes(data)
            print(f"compiled {output.name} ({len(data)} bytes)")

    total = len(MODULES) * len(STAGES)
    print(f"\n{total - failures}/{total} shaders compiled into {out_dir}")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
