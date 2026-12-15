const I64_MIN = -(1n << 63n);
const I64_MAX = (1n << 63n) - 1n;

/**
 * Canonical signed i64 microsecond wire format: `0`, `-12`, `12`.
 *
 * A leading plus, leading zeroes and negative zero (`-0`) are rejected so the same value has
 * exactly one wire spelling in JSON Schema, Rust and TypeScript.
 */
const CANONICAL_I64 = /^(?:0|-?[1-9][0-9]*)$/;

export function parseI64Micros(value: string): bigint {
  if (!CANONICAL_I64.test(value)) {
    throw new Error(`Invalid i64 microsecond encoding: ${value}`);
  }
  const parsed = BigInt(value);
  if (parsed < I64_MIN || parsed > I64_MAX) {
    throw new Error(`i64 microsecond value is out of range: ${value}`);
  }
  return parsed;
}

export function formatI64Micros(value: bigint): string {
  if (value < I64_MIN || value > I64_MAX) {
    throw new Error(`i64 microsecond value is out of range: ${value}`);
  }
  return value.toString(10);
}
