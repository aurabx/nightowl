// Finds the first free TCP port at or above a start port, for the dev server.
//
// Vite binds `localhost`, and Tauri's devUrl points at `localhost`. A port held
// on either IPv4 or IPv6 loopback cannot serve the app, so both are checked.
//
// Usage: node scripts/dev-port.mjs [startPort]
// Prints the chosen port on stdout. On failure, prints the reason on stderr and exits 1.

import net from "node:net";
import { pathToFileURL } from "node:url";

export const DEFAULT_DEV_PORT = 5173;
const MAX_PORT = 65535;

// Resolves true when nothing is listening on host:port. A loopback family the
// machine does not have (for example no IPv6) counts as free for that family.
function isPortFree(port, host) {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.once("error", (error) => {
      if (error.code === "EADDRINUSE") {
        resolve(false);
      } else if (error.code === "EADDRNOTAVAIL" || error.code === "EAFNOSUPPORT") {
        resolve(true);
      } else {
        reject(new Error(`Could not probe ${host}:${port}: ${error.message}`));
      }
    });
    server.listen(port, host, () => {
      server.close(() => resolve(true));
    });
  });
}

export async function findFreePort(startPort = DEFAULT_DEV_PORT) {
  for (let port = startPort; port <= MAX_PORT; port += 1) {
    if ((await isPortFree(port, "127.0.0.1")) && (await isPortFree(port, "::1"))) {
      return port;
    }
  }
  throw new Error(`No free port from ${startPort} to ${MAX_PORT}.`);
}

function parseStartPort(raw) {
  const port = Number(raw);
  if (!Number.isInteger(port) || port < 1 || port > MAX_PORT) {
    throw new Error(`Start port must be an integer from 1 to ${MAX_PORT}, got "${raw}".`);
  }
  return port;
}

async function main(argv) {
  const startPort = argv.length > 0 ? parseStartPort(argv[0]) : DEFAULT_DEV_PORT;
  process.stdout.write(`${await findFreePort(startPort)}\n`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2)).catch((error) => {
    process.stderr.write(`${error.message}\n`);
    process.exit(1);
  });
}
