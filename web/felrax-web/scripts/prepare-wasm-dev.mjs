import { access, cp, mkdir, rm } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const workspace = path.resolve(here, "../../..");
const source = path.join(workspace, "crates/felrax-wasm-sdk/pkg-browser");
const target = path.resolve(here, "../public/wasm");

try {
  await Promise.all([
    access(path.join(source, "felrax_wasm_sdk.js")),
    access(path.join(source, "felrax_wasm_sdk_bg.wasm")),
  ]);
} catch {
  throw new Error(
    `Built Felrax WASM files were not found in ${source}. Run ` +
      "`felrax-cli build wasm --fast --standalone` from the repository root first.",
  );
}

await rm(target, { recursive: true, force: true });
await mkdir(path.dirname(target), { recursive: true });
await cp(source, target, { recursive: true });
