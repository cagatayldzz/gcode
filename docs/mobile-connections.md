# Mobile: saved computers and connections

How the phone holds several pairings, tells why one does not connect, and what was decided about a relay. Pairing, the pinned
connection and the protocol are in [Mobile access](./mobile.md).

## Saved computers

Settings → **Computers** lists every computer the phone was paired with. A computer is told apart by its certificate pin, so
scanning its code again updates its address and secret and keeps everything held for it. One computer is **in use**; another is
used only after the user picks it, opens one of its notifications or pairs it. Removing the one in use selects no other.

The catalog (name, pairing, last seen, last state, listed capabilities) is one Keychain item of this device (`HostCatalog`). The
single pairing of an earlier app moves into it on the first launch.

| Kept per computer | Where |
| --- | --- |
| file drafts, unsent messages | `drafts/` in Application Support, a folder per pin |
| changes of unknown outcome | `operations/<pin>.json` |
| open tab, project, files | the app's preferences, `navigation.<pin>` |
| connection log | memory only |

Switching closes the session and its connections and builds the screens anew, so nothing read from one computer is shown, or
written to, another. Removing a computer deletes all of the above for it.

What exists once follows the computer in use:

- **Local notifications** look only at it. The others are never asked in the background.
- **Push** moves with it: the computer left is sent a revocation. One that cannot be reached then keeps its registration until
  its lease lapses or the new one replaces it at the same sender, so it may still send a fixed sentence; tapping it says that
  the phone is not working with that computer.
- **The Live Activity** of the computer left ends.

While the list is on screen, the other computers are greeted (`hello` only) one after the other: a reachable one at most every
30 seconds, an absent one after twice as long each time, up to five minutes. Pulling down asks all at once. In the computer in
use, the list is read every 3 seconds, and less often while it stays away, up to every 30; a lost subscription waits up to 10. A
change of the phone's network asks at once. Nothing is scanned or discovered: the phone only dials addresses from pairing links.

## Where work runs

Everything runs on the computer in use. The only other place offered is a saved SSH connection of that computer, opened as a
terminal there; the phone shows the route (phone → computer → connection name) and asks before it starts. It sends the name, never
a command or an address. Headless runtimes and cloud environments are not offered: the computer has neither yet (issues #506 and
#507), and the phone provisions nothing.

## Telling failures apart

| State | Means | Remedy |
| --- | --- | --- |
| Not reachable | no address answered | wake the computer, check the network or VPN |
| Pair again | the secret was refused | scan the code again |
| Update needed | the protocol versions do not fit | update the app that is behind |
| Certificate mismatch | what answered is not the paired computer | check the network; pair again only if the computer was set up anew |

The pin is checked as before: a connection with another certificate is closed before anything is sent. The next address of the
pairing is still tried, since another device may hold one of them.

## Diagnostics

**Connection diagnostics** shows, for the time since the app started: the phone's network, connects with the kind of route and
the greeting's round trip, failures with a fixed reason, why a connection was dropped before a reconnect, the last answer and the
bytes of protocol lines sent and received. TLS overhead and preview traffic are not counted. At most 200 events are kept, in
memory only.

**Export report** shares this as text when the user asks. It takes no free text, so it cannot hold a token, a pin, a computer's
name, a file name or a transcript. Addresses and the port are added only with **Include addresses**, which is off each time.

## A relay, evaluated and not built

Away from home the phone needs a route to the computer, today a private network such as Tailscale. An authenticated relay of the
RPC protocol would remove that need. **It is not implemented, and nothing mandatory or hosted is added.** This is what one would
have to meet first.

| Threat | Required |
| --- | --- |
| the relay reads or changes traffic | the existing TLS with the pinned certificate runs end to end inside the relayed stream; the relay holds no key of it |
| the relay or a stranger uses the computer | the pairing secret is still required inside TLS; the relay has its own credential, per computer and device, which opens nothing by itself |
| a stolen relay credential | short expiry (at most a day, renewed by the computer), revoked by **Unpair all phones** and by switching it off |
| abuse and cost | limits per computer on connections, bandwidth and daily bytes, enforced by the relay, which the user or their team runs and pays for |
| metadata | the relay sees both network addresses, times and sizes; this must be said where it is switched on |
| the relay is away | direct addresses are always tried first and keep working without it |

It would be off by default, switched on at the computer, and separate from the [push sender](./mobile.md#push-notifications),
which only forwards fixed sentences and must not become a tunnel. Given that a private network already provides encrypted
reachability without a service of ours, the relay is not worth its operating and security cost now.
