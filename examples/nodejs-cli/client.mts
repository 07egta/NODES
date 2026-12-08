import { execFile } from 'node:child_process';

export type Edit =
  | { op: 'add'; alias: string; kind: 'number' | 'add' | 'box' | 'output'; position: [number, number] }
  | { op: 'set'; node: string; input: string; value: number }
  | { op: 'connect'; from: string; to: string; input: string };
export type Request = { api_version: 1; edits: Edit[] };
export type Command = 'build' | 'apply' | 'validate' | 'evaluate' | 'export-stl';
type JsonObject = Record<string, unknown>;
export type Options = { timeoutMs?: number; maxBuffer?: number; prefix?: readonly string[] };
export class ProtocolError extends Error {}
export class ProcessError extends Error {}
export class CliError extends Error {
  readonly code: string;
  readonly exitCode: number;
  readonly nodes: { node_id: number; message: string }[];
  constructor(code: string, message: string, exitCode: number, nodes: CliError['nodes']) {
    super(message);
    this.name = 'CliError';
    this.code = code;
    this.exitCode = exitCode;
    this.nodes = nodes;
  }
}
function object(value: unknown, field: string): JsonObject {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) throw new ProtocolError(field);
  return value as JsonObject;
}
function text(value: unknown, field: string): string {
  if (typeof value !== 'string') throw new ProtocolError(field);
  return value;
}
function integer(value: unknown, field: string): number {
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) throw new ProtocolError(field);
  return value;
}
function list(value: unknown, field: string): unknown[] {
  if (!Array.isArray(value)) throw new ProtocolError(field);
  return value;
}
function finite(value: unknown, field: string): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) throw new ProtocolError(field);
  return value;
}

// No shell, no global working-directory mutation, one process per invocation.
// prefix is only for fixtures or a caller-selected executable wrapper.
export async function callCli(executable: string, command: Command, args: readonly string[], options: Options = {}): Promise<JsonObject> {
  const timeout = options.timeoutMs ?? 30_000;
  const maxBuffer = options.maxBuffer ?? 8 * 1024 * 1024;
  if (!Number.isSafeInteger(timeout) || timeout <= 0 || timeout > 2_147_483_647 || !Number.isSafeInteger(maxBuffer) || maxBuffer <= 0) {
    throw new RangeError('Invalid process limits');
  }
  const { stdout, status } = await new Promise<{ stdout: string; status: number }>((resolve, reject) => {
    execFile(executable, [...(options.prefix ?? []), command, ...args], {
      encoding: 'utf8', shell: false, windowsHide: true, timeout, maxBuffer,
    }, (error, stdout) => {
      if (!error) return resolve({ stdout, status: 0 });
      if (!error.killed && !error.signal && (error.code === 1 || error.code === 2)) {
        return resolve({ stdout, status: error.code });
      }
      reject(new ProcessError('CLI launch, timeout, output limit or unexpected termination', { cause: error }));
    });
  });
  let value: unknown;
  try { value = JSON.parse(stdout); } catch (cause) { throw new ProtocolError('Invalid CLI JSON', { cause }); }
  const response = object(value, 'response');
  if (response.cli_version !== 1 || response.api_version !== 1 || response.command !== command) {
    throw new ProtocolError('Unexpected CLI/API version or command');
  }
  if (response.ok === true && status === 0 && !('error' in response)) return object(response.result, 'result');
  if (response.ok !== false || status === 0 || 'result' in response) throw new ProtocolError('Exit code / envelope mismatch');
  const error = object(response.error, 'error');
  const code = text(error.code, 'error.code');
  if ((status === 2) !== (code === 'usage')) throw new ProtocolError('Exit code / error code mismatch');
  const nodes = list(error.nodes, 'error.nodes').map((entry) => {
    const node = object(entry, 'error node');
    return { node_id: integer(node.node_id, 'node_id'), message: text(node.message, 'message') };
  });
  throw new CliError(code, text(error.message, 'error.message'), status, nodes);
}

// Decode only the documented subset used here; unknown extra fields are allowed.
// Reject u64 node IDs outside JS's exact integer range rather than rounding them.
export type NodeSummary = { id: number; kind: string; preview: unknown[] | undefined };
export function readEvaluation(result: JsonObject): NodeSummary[] {
  const evaluation = object(result.evaluation, 'evaluation');
  if (evaluation.cancelled !== false) throw new ProtocolError('Evaluation cancelled or malformed');
  const ids = new Set<number>();
  return list(evaluation.nodes, 'evaluation.nodes').map((entry) => {
    const node = object(entry, 'node');
    const id = integer(node.node_id, 'node_id');
    if (ids.has(id)) throw new ProtocolError('Duplicate node ID');
    ids.add(id);
    if (typeof node.disabled !== 'boolean') throw new ProtocolError('node.disabled');
    const preview = node.disabled ? undefined : list(object(node.data, 'node.data').preview, 'preview');
    return { id, kind: text(node.kind, 'node.kind'), preview };
  });
}
export function scalar(node: NodeSummary): number {
  if (node.preview?.length !== 1) throw new ProtocolError('Expected one scalar preview');
  const value = object(node.preview[0], 'scalar preview');
  if (value.kind !== 'number') throw new ProtocolError('Expected number preview');
  return finite(value.value, 'number.value');
}
export function readStl(result: JsonObject): { triangles: number; meshCount: number; volume: number } {
  if (result.format !== 'binary_stl' || result.units !== 'millimeters' || result.printability_verified !== false) {
    throw new ProtocolError('Unexpected STL contract');
  }
  return { triangles: integer(result.triangles, 'triangles'), meshCount: integer(result.mesh_count, 'mesh_count'), volume: finite(result.signed_volume_mm3, 'signed_volume_mm3') };
}
