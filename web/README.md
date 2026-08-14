# ZGame Aleo web

The browser uses the same `aleo-mental-poker` implementation as the Rust
service. Build the WASM package before installing the Vite application:

```bash
wasm-pack build --target web --release web/client-wasm-aleo
cd web/app
pnpm install
pnpm test
pnpm build
```

For the local wallet/WASM smoke flow:

```bash
ALEO_NETWORK=mock \
ZGAME_ALEO_AUDIENCE=http://127.0.0.1:5173 \
ZGAME_ALEO_ALLOWED_ORIGIN=http://127.0.0.1:5173 \
ZGAME_ALEO_SESSION_SECRET=0707070707070707070707070707070707070707070707070707070707070707 \
cargo run -p zgame-aleo-server

cd web/app
VITE_ALEO_MOCK=true pnpm dev
```

Open `http://127.0.0.1:5173/?mockWallet=alice`. Mock mode is isolated to local
testing; Testnet mode requires a real Leo or Shield wallet signature.
