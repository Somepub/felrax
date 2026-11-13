const DATABASE_NAME = "felrax";
const DB_VERSION = 1;
const RECORD_STORE = "records";
const KEY_STORE = "keys";
const KEY_ID = "profile-aes-gcm";
const IV_BYTES = 12;

let dbPromise = null;
let keyPromise = null;

function request(req) {
  return new Promise((resolve, reject) => {
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
    req.onblocked = () => reject(new Error("indexeddb blocked"));
  });
}

function openDb() {
  if (dbPromise !== null) {
    return dbPromise;
  }
  dbPromise = new Promise((resolve, reject) => {
    if (typeof indexedDB === "undefined") {
      reject(new Error("indexedDB is unavailable"));
      return;
    }
    const open = indexedDB.open(DATABASE_NAME, DB_VERSION);
    open.onupgradeneeded = () => {
      const db = open.result;
      if (!db.objectStoreNames.contains(RECORD_STORE)) {
        db.createObjectStore(RECORD_STORE);
      }
      if (!db.objectStoreNames.contains(KEY_STORE)) {
        db.createObjectStore(KEY_STORE);
      }
    };
    open.onsuccess = () => resolve(open.result);
    open.onerror = () => reject(open.error);
    open.onblocked = () => reject(new Error("indexeddb open blocked"));
  }).catch((error) => {
    dbPromise = null;
    throw error;
  });
  return dbPromise;
}

async function readValue(store, id) {
  const db = await openDb();
  const tx = db.transaction(store, "readonly");
  return request(tx.objectStore(store).get(id));
}

async function writeValue(store, id, value) {
  const db = await openDb();
  const tx = db.transaction(store, "readwrite");
  const done = new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error || new Error("transaction aborted"));
  });
  tx.objectStore(store).put(value, id);
  await done;
}

function subtle() {
  const crypto = globalThis.crypto;
  if (!crypto?.subtle) {
    throw new Error("Encrypted browser storage requires WebCrypto; use HTTPS or localhost");
  }
  return crypto.subtle;
}

async function loadKey() {
  const api = subtle();
  const existing = await readValue(KEY_STORE, KEY_ID);
  if (existing) {
    if (existing.raw instanceof Uint8Array) {
      return api.importKey("raw", existing.raw, { name: "AES-GCM" }, false, [
        "encrypt",
        "decrypt",
      ]);
    }
    return existing;
  }

  const key = await api.generateKey({ name: "AES-GCM", length: 256 }, false, [
    "encrypt",
    "decrypt",
  ]);

  try {
    await writeValue(KEY_STORE, KEY_ID, key);
    return key;
  } catch (error) {
    const extractable = await api.generateKey({ name: "AES-GCM", length: 256 }, true, [
      "encrypt",
      "decrypt",
    ]);
    const raw = new Uint8Array(await api.exportKey("raw", extractable));
    await writeValue(KEY_STORE, KEY_ID, { raw });
    return api.importKey("raw", raw, { name: "AES-GCM" }, false, ["encrypt", "decrypt"]);
  }
}

function getKey() {
  if (keyPromise === null) {
    keyPromise = loadKey().catch((error) => {
      keyPromise = null;
      throw error;
    });
  }
  return keyPromise;
}

export async function loadRecord(id) {
  const api = subtle();
  const stored = await readValue(RECORD_STORE, id);
  if (stored === undefined) {
    return null;
  }

  if (!stored || Object.hasOwn(stored, "plaintext")
      || !(stored.iv instanceof Uint8Array) || stored.iv.length !== IV_BYTES
      || !(stored.data instanceof Uint8Array) || stored.data.length < 16) {
    throw new Error("Browser record is not a valid encrypted record");
  }

  const key = await getKey();

  const plaintext = await api.decrypt({ name: "AES-GCM", iv: stored.iv }, key, stored.data);
  return new Uint8Array(plaintext);
}

export async function saveRecord(id, bytes) {
  const api = subtle();
  const key = await getKey();

  const iv = new Uint8Array(IV_BYTES);
  globalThis.crypto.getRandomValues(iv);
  const data = new Uint8Array(await api.encrypt({ name: "AES-GCM", iv }, key, bytes));
  await writeValue(RECORD_STORE, id, { iv, data });
}

export function encryptionAvailable() {
  return Boolean(globalThis.crypto?.subtle);
}
