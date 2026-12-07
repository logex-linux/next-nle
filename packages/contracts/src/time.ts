const I64_MIN = -(1n << 63n);
const I64_MAX = (1n << 63n) - 1n;

export function parseI64Micros(value: string): bigint {
  if (!/^-?(0|[1-9][0-9]*)$/.test(value)) {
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
