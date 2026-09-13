import { cp, mkdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const source = path.resolve(here, "../../../crates/felrax-wasm-sdk/pkg");
const target = path.resolve(here, "../dist/wasm");

await mkdir(target, { recursive: true });
await cp(source, target, { recursive: true });
