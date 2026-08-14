import { describe, expect, it } from 'vitest';

import { connectedAddress, mockActionSignature, signatureString } from './wallet';

describe('Aleo wallet result normalization', () => {
  it('accepts textual and byte-encoded snarkVM signatures', () => {
    expect(signatureString('sign1example')).toBe('sign1example');
    expect(signatureString(new TextEncoder().encode('sign1bytes'))).toBe('sign1bytes');
  });

  it('rejects identities from another chain', () => {
    expect(connectedAddress('aleo1example')).toBe('aleo1example');
    expect(connectedAddress('mock:alice')).toBe('mock:alice');
    expect(() => connectedAddress('0x1234')).toThrow(/Aleo address/);
  });

  it('binds mock action signatures to both wallet and server message bytes', async () => {
    const message = Uint8Array.from([1, 2, 3, 4]);
    const alice = await mockActionSignature('mock:alice', message);
    expect(alice).toMatch(/^mock-action-signature:[0-9a-f]{64}$/);
    expect(await mockActionSignature('mock:alice', message)).toBe(alice);
    expect(await mockActionSignature('mock:bob', message)).not.toBe(alice);
  });

});
