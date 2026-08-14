# client-wasm-aleo

Browser bindings for the Aleo-native BLS12-377 mental-poker protocol in
`crates/aleo-mental-poker`.

Build with:

```bash
wasm-pack build --target web --release web/client-wasm-aleo
```

The JavaScript layer receives wallet-derived seed material, never an Aleo
private key. Private shuffle and reveal witnesses must be posted only to the
authenticated Aleo service endpoint.

