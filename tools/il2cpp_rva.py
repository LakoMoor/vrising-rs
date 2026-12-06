"""Resolve IL2CPP v31 method VAs/RVAs for pinned V Rising client or server binaries."""
import argparse
import hashlib
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "R-Rising" / "tools"))
from probe_type_registry import Probe  # noqa: E402


def resolve_methods(binary: Path, metadata: Path, queries: list[str]) -> list[tuple[str, str, int, int, str]]:
    probe = Probe(binary, metadata)
    m = probe.metadata
    matches = []
    for row in probe.type_rows:
        at = probe.typedefs + row["index"] * 88
        method_start = struct.unpack_from("<i", m, at + 36)[0]
        method_count = struct.unpack_from("<H", m, at + 64)[0]
        if method_start < 0:
            continue
        full_type = f"{row['namespace']}.{row['name']}" if row["namespace"] else row["name"]
        for j in range(method_count):
            mat = probe.methods + (method_start + j) * 36
            ni, _, _, _, _, _, token, _, _, _, _ = struct.unpack_from("<IiiiiiIHHHH", m, mat)
            mname = probe.string(ni)
            fq = f"{full_type}.{mname}"
            if any(q in fq for q in queries):
                matches.append((full_type, mname, token))

    b = probe.binary
    out = []
    for dll in (b"ProjectM.dll\x00", b"ProjectM.Shared.dll\x00", b"ProjectM.Gameplay.Systems.dll\x00"):
        str_off = b.find(dll)
        while str_off >= 0:
            str_va = None
            for va, raw_size, raw in probe.sections:
                if raw <= str_off < raw + raw_size:
                    str_va = va + (str_off - raw)
                    break
            if str_va:
                needle = struct.pack("<Q", str_va)
                pos = 0
                while True:
                    pos = b.find(needle, pos)
                    if pos < 0:
                        break
                    if pos + 24 <= len(b):
                        cnt, ptr = struct.unpack_from("<QQ", b, pos + 8)
                        if 100 < cnt < 500000:
                            try:
                                ptrs_off = probe.offset(ptr)
                                dll_label = dll.decode().rstrip("\x00")
                                for tname, mname, token in matches:
                                    rid = token & 0x00FFFFFF
                                    if 1 <= rid <= cnt:
                                        m_va = struct.unpack_from("<Q", b, ptrs_off + (rid - 1) * 8)[0]
                                        if m_va:
                                            out.append((tname, mname, m_va, m_va - probe.image_base, dll_label))
                            except ValueError:
                                pass
                    pos += 1
            str_off = b.find(dll, str_off + 1)
    return out


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", action="store_true", help="Inspect VRising_Server instead of client")
    ap.add_argument("--install", default=r"e:\Games\steamapps\common\VRising")
    ap.add_argument("queries", nargs="+")
    args = ap.parse_args()
    root = Path(args.install)
    if args.server:
        binary = root / "VRising_Server" / "GameAssembly.dll"
        metadata = root / "VRising_Server" / "VRisingServer_Data" / "il2cpp_data" / "Metadata" / "global-metadata.dat"
    else:
        binary = root / "GameAssembly.dll"
        metadata = root / "VRising_Data" / "il2cpp_data" / "Metadata" / "global-metadata.dat"

    sha = hashlib.sha256(binary.read_bytes()).hexdigest()
    print(f"# binary={binary} sha256={sha}")
    for tname, mname, va, rva, dll in resolve_methods(binary, metadata, args.queries):
        print(f"{dll}\t{tname}.{mname}\tVA=0x{va:x}\tRVA=0x{rva:x}")


if __name__ == "__main__":
    main()
