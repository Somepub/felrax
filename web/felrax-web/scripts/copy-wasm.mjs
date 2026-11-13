import { cp, mkdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const sourceDir = process.argv.includes("--hosted") ? "pkg" : "pkg-browser";
const source = path.resolve(here, `../../../crates/felrax-wasm-sdk/${sourceDir}`);
const target = path.resolve(here, "../dist/wasm");

await mkdir(target, { recursive: true });
await cp(source, target, { recursive: true });
