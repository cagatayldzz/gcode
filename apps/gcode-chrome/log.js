// What the assistant did, for the activity panel to show. Kept in the browser session only: it names pages and typed text, so it
// is never written to disk.

// The storage key the panel reads, and the most entries kept so that the log stays small.
export const LOG = "log";
const LIMIT = 300;

// Every change reads the whole log and writes it back, so changes run one after the other.
let queue = Promise.resolve();
function change(next) {
  queue = queue
    .then(async () => {
      const { [LOG]: entries = [] } = await chrome.storage.session.get(LOG);
      await chrome.storage.session.set({ [LOG]: next(entries).slice(-LIMIT) });
    })
    // The log only reports the work; failing to write it must not fail the work.
    .catch(() => {});
  return queue;
}

// Adds an entry and returns its id.
export async function record(fields) {
  const id = crypto.randomUUID();
  await change((entries) => [...entries, { id, time: Date.now(), status: "running", ...fields }]);
  return id;
}

// Changes an entry once more is known about it.
export function amend(id, fields) {
  return change((entries) => entries.map((entry) => (entry.id === id ? { ...entry, ...fields } : entry)));
}

// Empties the log.
export function clear() {
  return change(() => []);
}
