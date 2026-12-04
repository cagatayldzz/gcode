// An ES module with top-level await and an explicit public API.
import { readFile } from "node:fs/promises";

export const DEFAULT_PORT = 3000;
export const makeUrl = (port = DEFAULT_PORT) => new URL(`http://localhost:${port}`);

export async function loadSettings(fileUrl) {
  const source = await readFile(fileUrl, "utf8");
  const settings = JSON.parse(source);
  return {
    host: settings.server?.host ?? "localhost",
    port: settings.server?.port ?? DEFAULT_PORT,
    secure: Boolean(settings.tls),
  };
}

export default await loadSettings(new URL("./settings.json", import.meta.url));
