#!/usr/bin/env node
// A fake T3 endpoint for local runs of the Electron shell: arca-harnessd
// refuses to start without a T3 WebSocket to connect to, so sidecar smoke
// tests and daemon-only development need one that accepts the upgrade and
// answers nothing. No real T3 installation, accounts, or tokens are involved;
// pass any string as the t3 token in the daemon config.

import { createServer } from "node:http";
import { createHash } from "node:crypto";

const WEBSOCKET_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

const server = createServer((_request, response) => {
  response.writeHead(426);
  response.end();
});

server.on("upgrade", (request, socket) => {
  const key = request.headers["sec-websocket-key"];
  if (typeof key !== "string") {
    socket.destroy();
    return;
  }
  const accept = createHash("sha1").update(`${key}${WEBSOCKET_GUID}`).digest("base64");
  socket.write(
    `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`,
  );
  // The upgrade is the only thing the daemon needs to start; frames go unanswered.
  socket.on("error", () => socket.destroy());
});

const port = Number(process.argv[2] ?? 0);
server.listen(port, "127.0.0.1", () => {
  console.log(`fake-t3 listening on ws://127.0.0.1:${server.address().port}`);
});
