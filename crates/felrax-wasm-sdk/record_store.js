const DATABASE_NAME = "felrax";
const DB_VERSION = 1;
const RECORD_STORE = "records";
const KEY_STORE = "keys";
const KEY_ID = "profile-aes-gcm";
const IV_BYTES = 12;
// Changing this chunk size requires migrating existing archives.
const TILE_CHUNK_BYTES = 8 * 1024 * 1024;
const TILE_WRITE_BATCH_CHUNKS = 2;
const MAX_TILE_ARCHIVE_BYTES = 4 * 1024 * 1024 * 1024;
const TILE_CHUNK_CACHE_BYTES = 32 * 1024 * 1024;

let dbPromise = null;
let keyPromise = null;
const tileChunkCache = new Map();
let tileChunkCacheBytes = 0;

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

export async function deleteRecord(id) {
  const db = await openDb();
  const tx = db.transaction(RECORD_STORE, "readwrite");
  const done = new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error || new Error("transaction aborted"));
  });
  tx.objectStore(RECORD_STORE).delete(id);
  await done;
}

function tileChunkKey(id, index) {
  return `felrax-local-tile:${id}:${index}`;
}

function tileChunkAad(id, index, size) {
  return new TextEncoder().encode(`${id}:${index}:${size}`);
}

function tileChunkCacheKey(id, index, size) {
  return `${id}:${index}:${size}`;
}

function cachedTileChunk(key) {
  const value = tileChunkCache.get(key);
  if (!value) {
    return null;
  }
  tileChunkCache.delete(key);
  tileChunkCache.set(key, value);
  return value;
}

function cacheTileChunk(key, bytes) {
  if (bytes.byteLength > TILE_CHUNK_CACHE_BYTES) {
    return;
  }
  const old = tileChunkCache.get(key);
  if (old) {
    tileChunkCacheBytes -= old.byteLength;
    tileChunkCache.delete(key);
  }
  while (tileChunkCacheBytes + bytes.byteLength > TILE_CHUNK_CACHE_BYTES) {
    const oldestKey = tileChunkCache.keys().next().value;
    if (oldestKey === undefined) {
      break;
    }
    tileChunkCacheBytes -= tileChunkCache.get(oldestKey).byteLength;
    tileChunkCache.delete(oldestKey);
  }
  tileChunkCache.set(key, bytes);
  tileChunkCacheBytes += bytes.byteLength;
}

async function encryptTileChunk(id, index, size, bytes) {
  const api = subtle();
  const key = await getKey();
  const iv = new Uint8Array(IV_BYTES);
  globalThis.crypto.getRandomValues(iv);
  const data = new Uint8Array(await api.encrypt(
    { name: "AES-GCM", iv, additionalData: tileChunkAad(id, index, size) },
    key,
    bytes,
  ));
  return { iv, data };
}

async function decryptTileChunk(id, index, size, stored) {
  if (!stored || !(stored.iv instanceof Uint8Array) || stored.iv.length !== IV_BYTES
      || !(stored.data instanceof Uint8Array) || stored.data.length < 16) {
    throw new Error(`Encrypted tile chunk ${index} is missing or invalid`);
  }
  const key = await getKey();
  const plaintext = await subtle().decrypt(
    { name: "AES-GCM", iv: stored.iv, additionalData: tileChunkAad(id, index, size) },
    key,
    stored.data,
  );
  return new Uint8Array(plaintext);
}

async function writeValues(entries) {
  const db = await openDb();
  const tx = db.transaction(RECORD_STORE, "readwrite");
  const done = new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error || new Error("transaction aborted"));
  });
  const store = tx.objectStore(RECORD_STORE);
  for (const [key, value] of entries) {
    store.put(value, key);
  }
  await done;
}

async function deleteTileArchiveChunks(id) {
  const db = await openDb();
  const tx = db.transaction(RECORD_STORE, "readwrite");
  const done = new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error || new Error("transaction aborted"));
  });
  const store = tx.objectStore(RECORD_STORE);
  const range = IDBKeyRange.bound(`felrax-local-tile:${id}:`, `felrax-local-tile:${id}:\uffff`);
  const cursorRequest = store.openKeyCursor(range);
  cursorRequest.onsuccess = () => {
    const cursor = cursorRequest.result;
    if (cursor) {
      store.delete(cursor.primaryKey);
      cursor.continue();
    }
  };
  await done;
  const prefix = `${id}:`;
  for (const [key, bytes] of tileChunkCache) {
    if (key.startsWith(prefix)) {
      tileChunkCacheBytes -= bytes.byteLength;
      tileChunkCache.delete(key);
    }
  }
}

export async function saveTileArchive(id, file) {
  const size = Number(file?.size);
  if (!Number.isSafeInteger(size) || size <= 0) {
    throw new Error("Selected PMTiles archive is empty or has an invalid size");
  }
  if (size > MAX_TILE_ARCHIVE_BYTES) {
    throw new Error("Browser PMTiles archives are limited to 4 GiB");
  }

  let estimate = null;
  try {
    estimate = await globalThis.navigator?.storage?.estimate?.();
  } catch (_) {}
  if (estimate?.quota != null && estimate?.usage != null) {
    const required = size + Math.ceil(size / TILE_CHUNK_BYTES) * 64;
    if (estimate.quota - estimate.usage < required) {
      throw new Error("This browser does not have enough available site storage for this PMTiles archive");
    }
  }

  try {
    const count = Math.ceil(size / TILE_CHUNK_BYTES);
    // Encrypt each batch before opening its write transaction, which can auto-commit while idle.
    for (let first = 0; first < count; first += TILE_WRITE_BATCH_CHUNKS) {
      const writes = [];
      const end = Math.min(count, first + TILE_WRITE_BATCH_CHUNKS);
      for (let index = first; index < end; index += 1) {
        const startByte = index * TILE_CHUNK_BYTES;
        const endByte = Math.min(size, startByte + TILE_CHUNK_BYTES);
        const bytes = new Uint8Array(await file.slice(startByte, endByte).arrayBuffer());
        let encrypted;
        try {
          encrypted = await encryptTileChunk(id, index, size, bytes);
        } finally {
          bytes.fill(0);
        }
        writes.push([tileChunkKey(id, index), encrypted]);
      }
      await writeValues(writes);
    }
  } catch (error) {
    try {
      await deleteTileArchiveChunks(id);
    } catch (_) {}
    if (error?.name === "QuotaExceededError") {
      throw new Error("The browser ran out of site storage while saving this PMTiles archive");
    }
    throw error;
  }
}

export async function readTileArchiveRange(id, size, offset, length) {
  if (!Number.isSafeInteger(size) || !Number.isSafeInteger(offset)
      || !Number.isSafeInteger(length) || size < 0 || offset < 0 || length < 0
      || offset + length > size || length > 64 * 1024 * 1024) {
    throw new Error("Requested PMTiles range is invalid or exceeds 64 MiB");
  }
  if (length === 0) {
    return new Uint8Array(0);
  }

  const first = Math.floor(offset / TILE_CHUNK_BYTES);
  const last = Math.floor((offset + length - 1) / TILE_CHUNK_BYTES);
  const output = new Uint8Array(length);
  let written = 0;
  for (let index = first; index <= last; index += 1) {
    const cacheKey = tileChunkCacheKey(id, index, size);
    let chunk = cachedTileChunk(cacheKey);
    if (!chunk) {
      const stored = await readValue(RECORD_STORE, tileChunkKey(id, index));
      if (stored === undefined) {
        throw new Error(`PMTiles data is incomplete: encrypted chunk ${index} is missing`);
      }
      chunk = await decryptTileChunk(id, index, size, stored);
      cacheTileChunk(cacheKey, chunk);
    }
    const chunkStart = index * TILE_CHUNK_BYTES;
    const copyStart = Math.max(offset, chunkStart) - chunkStart;
    const copyEnd = Math.min(offset + length, chunkStart + chunk.length) - chunkStart;
    const part = chunk.subarray(copyStart, copyEnd);
    output.set(part, written);
    written += part.length;
  }
  if (written !== length) {
    throw new Error("PMTiles archive ended before the requested range");
  }
  return output;
}

export async function deleteTileArchive(id) {
  await deleteTileArchiveChunks(id);
}

export function encryptionAvailable() {
  return Boolean(globalThis.crypto?.subtle);
}
