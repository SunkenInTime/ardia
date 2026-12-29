import { dataRoot } from "./control.ts";
import { controlFilePath, EndpointError, type ControlRecord, readControlFile } from "./browse/endpoint.ts";
import { dirname } from "node:path";
import { envSet, expandUser, LINUX, purePath } from "./paths.ts";

export { controlFilePath, dataRoot, EndpointError };

export function chromiumDir(root: string, linux = LINUX, named = false): string {
  return dirname(controlFilePath(root, linux, named));
}

export function explicitDataRoot(dataDir: string | undefined): string | null {
  const root = dataDir || envSet("ARDIA_DATA_DIR");
  return root ? purePath(expandUser(root)) : null;
}

export function requireControl(root: string, named = false): ControlRecord {
  return readControlFile(controlFilePath(root, LINUX, named), undefined, true, named ? root : undefined);
}
