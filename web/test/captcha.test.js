// Lo SHA-256 della verifica automatica: deve dare le stesse impronte del server (sha2 in Rust).
import './setup-i18n.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { sha256, solve, encode } from '../src/captcha.js';

test('sha256 come quello standard', () => {
  assert.equal(sha256('abc'), 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
  assert.equal(sha256(''), 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855');
  for (const s of ['a'.repeat(55), 'a'.repeat(56), 'a'.repeat(64), 'x'.repeat(200), '0123abcdef?m=accesso&c=1795000000&e=1795000600123456', 'città']) {
    assert.equal(sha256(s), createHash('sha256').update(s, 'utf8').digest('hex'), s);
  }
});

test('risolve una sfida', () => {
  const salt = '0123456789abcdef0123456789abcdef?m=accesso&c=1&e=2';
  const challenge = createHash('sha256').update(`${salt}4321`).digest('hex');
  assert.equal(solve(salt, challenge, 10000), 4321);
  assert.equal(solve(salt, challenge, 100), -1);
  const v = JSON.parse(Buffer.from(encode({ algorithm: 'SHA-256', challenge, salt, signature: 'f', maxnumber: 10000 }, 4321), 'base64').toString());
  assert.deepEqual(v, { algorithm: 'SHA-256', challenge, number: 4321, salt, signature: 'f', maxnumber: 10000 });
});

test('abbastanza veloce', () => {
  const t = performance.now();
  for (let n = 0; n < 50000; n++) sha256(`0123456789abcdef0123456789abcdef?m=accesso&c=1795000000&e=1795000600${n}`);
  const ms = performance.now() - t;
  console.log(`50 000 impronte in ${Math.round(ms)} ms`);
  assert.ok(ms < 5000);
});
