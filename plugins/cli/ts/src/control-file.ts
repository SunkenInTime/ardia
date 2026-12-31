import { type ControlTarget, targetControlFile } from "./control.ts";
import { controlFilePath, EndpointError, type ControlRecord, readControlFile } from "./browse/endpoint.ts";
import { dirname } from "node:path";
import { LINUX } from "./paths.ts";

export { controlFilePath, EndpointError };

export function chromiumDir(root: string, linux = LINUX, named = false): string {
  return dirname(controlFilePath(root, linux, named));
}

export function requireControl(target: ControlTarget): ControlRecord {
  return readControlFile(targetControlFile(target), undefined, true, target.isDefault ? undefined : target.root);
}
