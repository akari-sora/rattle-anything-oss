"""Writes a Rattle program with no IO that calls the C example's port on its recorded cases.

It is for one experiment: building the port with Rattle's bootstrap (antt alone), which can't
resolve `std` on a machine with 16 GiB. The program uses `core` alone and returns how many cases
differ, up to 255.
"""
import json
import sys

cases_path, out_path = sys.argv[1], sys.argv[2]
INT = {"clamp": ("i32", "i32"), "gcd": ("i64", "i64")}


def wrap(value, bits):
    low = value & ((1 << bits) - 1)
    return low - (1 << bits) if low >= 1 << (bits - 1) else low


def integer(value, ty):
    # The least value's digits don't fit the type before the minus sign applies.
    if value == -(1 << (int(ty[1:]) - 1)):
        return f"{ty}::MIN"
    return f"({value}{ty})"


def bytes_literal(text):
    raw = text.encode("utf-8")
    return 'b"' + "".join(f"\\x{byte:02x}" for byte in raw) + '"'


def float_bits(value):
    import struct
    if isinstance(value, dict):
        value = {"NaN": float("nan"), "Infinity": float("inf"), "-Infinity": float("-inf"), "-0": -0.0}[value["$num"]]
    return struct.unpack("<Q", struct.pack("<d", float(value)))[0]


checks = []
for line in open(cases_path, encoding="utf-8"):
    if not line.strip():
        continue
    case = json.loads(line)
    name, args = case["fn"], case["args"]
    if "ok" not in case:
        raise SystemExit(f"a case of {name} has no `ok`")
    ok = case["ok"]
    if name in ("adler32", "fnv1a"):
        arg = "none()" if args[0] is None else f"text({bytes_literal(args[0])})"
        checks.append(f"port::{name}({arg}) == {ok}u32")
    elif name == "clamp":
        a = ", ".join(integer(wrap(arg, 32), "i32") for arg in args)
        checks.append(f"port::clamp({a}) == {integer(ok, 'i32')}")
    elif name == "gcd":
        a = ", ".join(integer(wrap(arg, 64), "i64") for arg in args)
        checks.append(f"port::gcd({a}) == {integer(ok, 'i64')}")
    elif name == "mean3":
        a = ", ".join(f"f64::from_bits({float_bits(arg)}u64)" for arg in args)
        checks.append(f"same(port::mean3({a}), {float_bits(ok)}u64)")
    else:
        raise SystemExit(f"unknown function {name}")

GROUP = 12
out = [
    "//! Written by embed.py from the C example's recording: every recorded case as a call, with no IO.",
    "",
    "#![dialect(Rust)]",
    "",
    "use checksum_port::port;",
    "",
    "fn text(raw: &[u8]) -> Option<&[u8]> {",
    "    Some(raw)",
    "}",
    "",
    "fn none() -> Option<&'static [u8]> {",
    "    None",
    "}",
    "",
    "/// Whether a result is the recorded one: the same bits, or both a NaN.",
    "fn same(got: f64, bits: u64) -> bool {",
    "    let want = f64::from_bits(bits);",
    "    got.to_bits() == bits || (got.is_nan() && want.is_nan())",
    "}",
    "",
]
groups = [checks[at:at + GROUP] for at in range(0, len(checks), GROUP)]
for index, group in enumerate(groups):
    out.append(f"fn group_{index}() -> u32 {{")
    out.append("    let mut bad: u32 = 0;")
    for check in group:
        out.append(f"    if !({check}) {{")
        out.append("        bad += 1;")
        out.append("    }")
    out.append("    bad")
    out.append("}")
    out.append("")
out.append("fn main() -> u8 {")
out.append("    let mut bad: u32 = 0;")
for index in range(len(groups)):
    out.append(f"    bad += group_{index}();")
out.append("    if bad > 255 { 255 } else { bad as u8 }")
out.append("}")
open(out_path, "w", encoding="utf-8").write("\n".join(out) + "\n")
print(f"{len(checks)} cases in {len(groups)} functions")
