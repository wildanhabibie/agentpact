# AGENTPACT frontend — read-only testnet dashboard

Static dashboard for the AGENTPACT milestone escrow contract on **Stellar
Testnet** (test assets have no monetary value). No build step, no CDN, no
keys, no signing: `index.html` + `style.css` + `app.js` (ES module) plus
`assets/hero.webp`.

## Run it

Serve from the **repo root** (the page loads the Stellar SDK browser bundle
from the repo's local `node_modules`, so `../node_modules/...` must resolve):

```sh
# from the agentpact repo root
python3 -m http.server 8000
# or: npx serve .
```

Then open <http://localhost:8000/frontend/>.

Opening `frontend/index.html` via `file://` will not work reliably (module
scripts and the SDK path need HTTP). The dashboard needs internet access to
reach the public testnet RPC at `https://soroban-testnet.stellar.org`;
without it, the page shows the recorded evidence from
`../evidence/testnet-run.json`, clearly labelled as not live.

## What it does

- Reads live contract state on load via Soroban RPC `simulateTransaction`:
  `get_agreement(0)`, `get_accounting(0)`, `get_agreement(1)`,
  `get_accounting(1)` for contract
  `CAXN26VWN4QZKCCTO3VRMJUHVL3OWD7ATF2A7JDPBBJ6ADWZ22WQOGAD`.
  Simulation uses the owner's public address as source and signs nothing.
- Shows agreement status, owner/worker/reviewer, milestone amounts, statuses
  and evidence digests, and accounting (funded / released / refunded /
  remaining) in XLM and stroops, with the invariant
  `funded = released + refunded + remaining` checked in the page.
- Lists all 14 demonstration transactions with stellar.expert testnet links.
- Verifies a deliverable locally: SHA-256 via `crypto.subtle` (file input or
  pasted text, nothing uploaded), compared against the evidence digest and
  the on-chain milestone evidence. A match proves integrity, not quality.
  The sample button loads the exact bytes of
  `../examples/sample-worker/deliverable.json` and should match.
- Explains role authorization (owner / worker / reviewer; resolver is v2).
  Action buttons are disabled with reasons — this dashboard cannot sign;
  state-changing calls happen from each role's wallet or the Stellar CLI.

## Screenshots

`evidence/dashboard-desktop.png` (1280×800) and
`evidence/dashboard-mobile.png` (390×844), captured with headless Chromium
against the live testnet RPC.
