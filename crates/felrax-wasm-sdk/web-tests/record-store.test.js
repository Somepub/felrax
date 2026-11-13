import assert from "node:assert/strict";
import { webcrypto } from "node:crypto";
import test from "node:test";

let moduleId = 0;

function database({ rejectCryptoKey = false } = {}) {
  const stores = new Map();
  const db = {
    objectStoreNames: { contains: name => stores.has(name) },
    createObjectStore: name => stores.set(name, new Map()),
    transaction(name) {
      const tx = {
        objectStore() {
          const store = stores.get(name);
          return {
            get(id) {
              const req = {};
              queueMicrotask(() => {
                req.result = store.get(id);
                req.onsuccess();
              });
              return req;
            },
            put(value, id) {
              if (rejectCryptoKey && value?.constructor?.name === "CryptoKey") {
                throw new DOMException("CryptoKey cannot be cloned", "DataCloneError");
              }
              store.set(id, structuredClone(value));
              setImmediate(() => tx.oncomplete?.());
            },
          };
        },
      };
      return tx;
    },
  };
  return {
    stores,
    open() {
      const req = {};
      queueMicrotask(() => {
        req.result = db;
        req.onupgradeneeded();
        req.onsuccess();
      });
      return req;
    },
  };
}

async function storage(t, options = {}) {
  const originalCrypto = Object.getOwnPropertyDescriptor(globalThis, "crypto");
  const originalDb = Object.getOwnPropertyDescriptor(globalThis, "indexedDB");
  const db = database(options);
  Object.defineProperty(globalThis, "crypto", { configurable: true, value: webcrypto });
  Object.defineProperty(globalThis, "indexedDB", { configurable: true, value: db });
  t.after(() => {
    for (const [name, descriptor] of [["crypto", originalCrypto], ["indexedDB", originalDb]]) {
      if (descriptor) Object.defineProperty(globalThis, name, descriptor);
      else delete globalThis[name];
    }
  });
  const api = await import(`../record_store.js?test=${moduleId++}`);
  return { ...api, db };
}

test("records persist as authenticated ciphertext and decrypt after reopening", async t => {
  const api = await storage(t);
  const bytes = new TextEncoder().encode("private identity and group keys");
  await api.saveRecord("profile", bytes);
  const stored = api.db.stores.get("records").get("profile");
  assert.deepEqual(Object.keys(stored).sort(), ["data", "iv"]);
  assert.notDeepEqual(stored.data, bytes);
  assert.equal(stored.iv.length, 12);
  const reopened = await import(`../record_store.js?test=${moduleId++}`);
  assert.deepEqual(await reopened.loadRecord("profile"), bytes);
  stored.data[0] ^= 1;
  await assert.rejects(api.loadRecord("profile"));
});

test("raw-key fallback still encrypts record contents", async t => {
  const api = await storage(t, { rejectCryptoKey: true });
  const bytes = new Uint8Array([1, 2, 3, 4]);
  await api.saveRecord("profile", bytes);
  assert.equal(api.db.stores.get("keys").get("profile-aes-gcm").raw.length, 32);
  assert.equal(Object.hasOwn(api.db.stores.get("records").get("profile"), "plaintext"), false);
  const reopened = await import(`../record_store.js?test=${moduleId++}`);
  assert.deepEqual(await reopened.loadRecord("profile"), bytes);
});

test("missing WebCrypto rejects reads and writes without opening storage", async t => {
  const api = await storage(t);
  Object.defineProperty(globalThis, "crypto", { configurable: true, value: undefined });
  assert.equal(api.encryptionAvailable(), false);
  await assert.rejects(api.saveRecord("profile", new Uint8Array([1])), /WebCrypto/);
  await assert.rejects(api.loadRecord("profile"), /WebCrypto/);
  assert.equal(api.db.stores.size, 0);
});

test("plaintext and malformed records are rejected and preserved", async t => {
  const api = await storage(t);
  assert.equal(await api.loadRecord("missing"), null);
  const records = api.db.stores.get("records");
  for (const value of [{ plaintext: new Uint8Array([1]) }, {}, null]) {
    records.set("profile", value);
    await assert.rejects(api.loadRecord("profile"), /valid encrypted record/);
    assert.equal(records.get("profile"), value);
  }
});
