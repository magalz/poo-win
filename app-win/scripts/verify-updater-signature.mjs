#!/usr/bin/env node
// Verifies a Tauri/minisign updater signature against a file and public key.
// usage: verify-updater-signature.mjs <file> <signature-file> <pubkey> [--version <version>]
import { createHash, createPublicKey, verify } from 'node:crypto';
import { readFileSync } from 'node:fs';

const ED25519_SPKI_PREFIX = Buffer.from('302a300506032b6570032100', 'hex');

function fail(message) {
  console.error(`verify-updater-signature: ${message}`);
  process.exit(1);
}

function parsePublicKey(text) {
  const trimmed = text.trim();
  const candidates = [];
  if (trimmed.includes('\n')) {
    for (const line of trimmed.split(/\r?\n/)) {
      const value = line.trim();
      if (value && !value.startsWith('untrusted comment:')) candidates.push(value);
    }
  } else {
    candidates.push(trimmed);
    try {
      const decoded = Buffer.from(trimmed, 'base64').toString('utf8');
      if (decoded.includes('untrusted comment:')) {
        for (const line of decoded.split(/\r?\n/)) {
          const value = line.trim();
          if (value && !value.startsWith('untrusted comment:')) candidates.push(value);
        }
      }
    } catch {
      // Not an encoded key file.
    }
  }
  for (const candidate of candidates) {
    const bin = Buffer.from(candidate, 'base64');
    if (bin.length !== 42) continue;
    const algorithm = bin.subarray(0, 2).toString('latin1');
    if (algorithm !== 'Ed' && algorithm !== 'ED') continue;
    const keyId = bin.subarray(2, 10);
    const rawKey = bin.subarray(10, 42);
    const key = createPublicKey({
      key: Buffer.concat([ED25519_SPKI_PREFIX, rawKey]),
      format: 'der',
      type: 'spki',
    });
    return { key, keyId };
  }
  fail('invalid public key');
}

function parseSignature(text) {
  let raw = text.trim();
  if (!raw.includes('\n') && !raw.startsWith('untrusted comment:')) {
    const decoded = Buffer.from(raw, 'base64').toString('utf8');
    if (decoded.startsWith('untrusted comment:')) raw = decoded;
  }
  const lines = raw.split(/\r?\n/);
  if (lines.length < 4) fail('signature file must contain four lines');
  const untrusted = lines[0];
  if (!untrusted.startsWith('untrusted comment:')) fail('missing untrusted comment line');
  const bin = Buffer.from(lines[1].trim(), 'base64');
  if (bin.length !== 74) fail('invalid signature length');
  const algorithm = bin.subarray(0, 2).toString('latin1');
  if (algorithm !== 'Ed' && algorithm !== 'ED') {
    fail(`unsupported signature algorithm ${JSON.stringify(algorithm)}`);
  }
  const keyId = bin.subarray(2, 10);
  const signature = bin.subarray(10, 74);
  const trustedLine = lines[2];
  if (!trustedLine.startsWith('trusted comment: ')) fail('missing trusted comment line');
  const trustedComment = trustedLine.slice('trusted comment: '.length);
  const globalSignature = Buffer.from(lines[3].trim(), 'base64');
  if (globalSignature.length !== 64) fail('invalid global signature length');
  return {
    prehashed: algorithm === 'ED',
    keyId,
    signature,
    trustedComment,
    globalSignature,
  };
}

function readVersion(trustedComment) {
  for (const field of trustedComment.split('\t')) {
    if (field.startsWith('version:')) return field.slice('version:'.length);
  }
  return null;
}

const args = process.argv.slice(2);
let expectedVersion = null;
const positional = [];
for (let i = 0; i < args.length; i += 1) {
  if (args[i] === '--version') {
    expectedVersion = args[i + 1];
    i += 1;
    if (!expectedVersion) fail('--version requires a value');
  } else {
    positional.push(args[i]);
  }
}
if (positional.length !== 3) {
  fail('usage: verify-updater-signature.mjs <file> <signature-file> <pubkey> [--version <version>]');
}
const [filePath, signaturePath, pubkeyArg] = positional;

let pubkeyText = pubkeyArg;
if (!pubkeyText.trim().includes('\n') && !pubkeyText.startsWith('RW') && !pubkeyText.startsWith('RU')) {
  try {
    pubkeyText = readFileSync(pubkeyArg, 'utf8');
  } catch {
    // Treat the argument as a literal base64 public key.
  }
}

const publicKey = parsePublicKey(pubkeyText);
const signature = parseSignature(readFileSync(signaturePath, 'utf8'));
if (!publicKey.keyId.equals(signature.keyId)) {
  fail('signature was created with a different key than the provided public key');
}

const fileBytes = readFileSync(filePath);
const signedData = signature.prehashed
  ? createHash('blake2b512').update(fileBytes).digest()
  : fileBytes;
if (!verify(null, signedData, publicKey.key, signature.signature)) {
  fail('file signature does not verify against the public key');
}

const globalMessage = Buffer.concat([
  signature.signature,
  Buffer.from(signature.trustedComment, 'utf8'),
]);
if (!verify(null, globalMessage, publicKey.key, signature.globalSignature)) {
  fail('trusted comment signature does not verify');
}

const signedVersion = readVersion(signature.trustedComment);
if (expectedVersion !== null) {
  if (signedVersion === null) {
    fail(`signature does not carry a signed version; expected ${expectedVersion}`);
  }
  if (signedVersion !== expectedVersion) {
    fail(`signature is bound to version ${signedVersion}, expected ${expectedVersion}`);
  }
}
console.log(
  `verify-updater-signature: ok${signedVersion !== null ? ` (version ${signedVersion})` : ''}`,
);
