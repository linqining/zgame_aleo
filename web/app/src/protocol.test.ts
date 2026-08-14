import { describe, expect, it } from 'vitest';

import { protocolSeedMaterial } from './protocol';

describe('Aleo protocol identity seed', () => {
  it('binds both the signed statement and returned wallet signature', () => {
    const signature = 'mock-signature:protocol-key';
    const alice = protocolSeedMaterial('address=mock:alice', signature);
    const bob = protocolSeedMaterial('address=mock:bob', signature);
    expect(alice).not.toBe(bob);
    expect(alice).toContain('signature=mock-signature:protocol-key');
  });
});
