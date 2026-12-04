# Syntax highlighting samples

To check language detection and token colors in the editor, save a code block under the filename shown above it.

The GitHub theme regression test uses the checked-in sample files and captures from the installed VS Code TextMate grammars with GitHub Dark Default and Light Default 6.4.1. Each reference stores a file's non-default spans by line as start byte, exclusive end byte and RGB color. The comparison omits whitespace, semantic tokens and bracket-pair decorations.

The baseline includes JavaScript modules, JSON with Comments lockfiles, XML/SVG, logs, shell, YAML with both extensions and plain-text TOML, Helm and text modes. The VS Code installation used for this baseline had no TOML or Helm language extension.

## `sample.css`

Open [sample.css](sample.css) directly.

## `sample.go`

```go
// Syntax sample: Go.
package main

import (
	"errors"
	"fmt"
	"os"
	str "strings"
)

const Limit = 16

var ErrMissing = errors.New("missing")

type Role int

const (
	Admin Role = iota
	Guest
)

type User struct {
	ID    int    `json:"id"`
	Name  string `json:"name"`
	Roles []Role
}

type Greeter interface {
	Greet(prefix string) string
}

func (u *User) Greet(prefix string) string {
	return fmt.Sprintf("%s, %s!", prefix, u.Name)
}

func find[T any](items []T, keep func(T) bool) (T, error) {
	var zero T
	for _, item := range items {
		if keep(item) {
			return item, nil
		}
	}
	return zero, ErrMissing
}

/* A block
   comment. */
func main() {
	users := []User{{ID: 1, Name: "ada"}, {ID: 2, Name: "bob"}}
	lookup := map[string]*User{}
	ch := make(chan int, 2)
	raw := `raw
string`
	r := 'x'
	go func() { ch <- 1 }()
	defer close(ch)
	for i, user := range users {
		lookup[str.ToUpper(user.Name)] = &users[i]
		switch {
		case user.ID > 1:
			fmt.Println(user.Greet("Hello"), raw, r, 0xFF, 3.5e2)
		default:
			continue
		}
	}
	if _, err := find(users, func(u User) bool { return u.ID == 3 }); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
```

## `sample.html`

Open [sample.html](sample.html) directly.

## `sample.js`

Open [sample.js](sample.js) directly.

## `sample.jsx`

```jsx
// Syntax sample: JSX.
import { useState } from "react";

const items = ["one", "two"];

export function Counter({ start = 0, label }) {
  const [value, setValue] = useState(start);

  return (
    <section className="counter" data-value={value} hidden={false}>
      <h1 id="title">{label ?? "Counter"}</h1>
      <p>
        Count: <strong>{value}</strong> &nbsp;&copy;
      </p>
      <button type="button" onClick={() => setValue((current) => current + 1)}>
        Add
      </button>
      <ul>
        {items.map((item) => (
          <li key={item} style={{ color: "red" }}>
            {item}
          </li>
        ))}
      </ul>
      {/* A JSX comment. */}
      {value > 3 ? <em>Many</em> : <Fallback reason="few" {...{ extra: true }} />}
      <>
        <input value={value} readOnly />
      </>
    </section>
  );
}

function Fallback({ reason }) {
  return <i>{reason}</i>;
}
```

## `sample.kt`

```kotlin
// Syntax sample: Kotlin.
package sample.app

import kotlin.math.max
import kotlinx.coroutines.*

/** A documented class. */
@Suppress("unused")
data class User(val id: Int, var name: String = "guest", val tags: List<String> = emptyList())

sealed interface Result<out T> {
    data class Ok<T>(val value: T) : Result<T>
    data class Failure(val error: Throwable) : Result<Nothing>
}

enum class Level(val weight: Int) { LOW(1), HIGH(10) }

object Registry {
    private val users = mutableMapOf<Int, User>()
    const val LIMIT = 16

    fun add(user: User): Boolean = users.putIfAbsent(user.id, user) == null
}

abstract class Base<T : Comparable<T>> {
    abstract fun compare(a: T, b: T): Int
    open fun describe(): String = "base"
}

fun User.greet(prefix: String = "Hello"): String = "$prefix, ${name.uppercase()}! ($id)"

inline fun <reified T> List<*>.firstOf(): T? = this.firstOrNull { it is T } as? T

suspend fun load(id: Int): Result<User> = withContext(Dispatchers.IO) {
    try {
        delay(100L)
        Result.Ok(User(id, "loaded"))
    } catch (error: Exception) {
        Result.Failure(error)
    }
}

fun main() = runBlocking {
    val raw = """
        raw "string" with $LIMIT
    """.trimIndent()
    val char = 'x'
    val number = 0xFF + 1_000L + 3.5f
    val users = listOf(User(1, "ada"), User(2, "bob", listOf("admin")))
    for ((index, user) in users.withIndex()) {
        when {
            user.id > 1 && user.tags.isNotEmpty() -> println(user.greet())
            index == 0 -> continue
            else -> break
        }
    }
    val result = load(max(1, 2))
    if (result is Result.Ok) println(result.value.name ?: "none") else println(raw + char + number)
    users.map { it.name }.filter { it.length > 2 }.forEach(::println)
}
```

## `sample.py`

```python
#!/usr/bin/env python3
"""Syntax sample: Python (module docstring)."""

import asyncio
import os.path as osp
from dataclasses import dataclass, field
from typing import Callable, Generic, Optional, TypeVar

T = TypeVar("T")
LIMIT: int = 0x10
PI = 3.14e-2
NAME = r"raw\string"


@dataclass(frozen=True)
class User:
    """A user with a name."""

    id: int
    name: str = "guest"
    tags: list[str] = field(default_factory=list)

    def greet(self, other: Optional["User"] = None) -> str:
        label = f"Hello, {self.name}! {other.name if other else ''}"
        return label.upper()

    @property
    def initials(self) -> str:
        return "".join(part[0] for part in self.name.split())

    @staticmethod
    def parse(raw: bytes) -> "User":
        return User(id=int(raw), name=raw.decode("utf-8"))


class Box(Generic[T]):
    def __init__(self, value: T) -> None:
        self.value = value

    def map(self, fn: Callable[[T], T]) -> "Box[T]":
        return Box(fn(self.value))


async def fetch(url: str, *args, **kwargs) -> dict:
    await asyncio.sleep(0.1)
    return {"url": url, "ok": True, "items": [1, 2, 3], "none": None}


def main() -> None:
    users = [User(1, "ada"), User(2, "bob")]
    squares = {n: n ** 2 for n in range(5) if n % 2 == 0}
    try:
        for user in users:
            if user.id > 1 and not user.tags:
                print(user.greet(), squares)
                continue
            elif user.name is None:
                break
    except (ValueError, KeyError) as error:
        raise RuntimeError("failed") from error
    finally:
        lambda x, y=2: x + y
    with open(osp.join(os.sep, "tmp"), "rb") as handle:
        assert handle, "no handle"


if __name__ == "__main__":
    main()
```

## `sample.swift`

```swift
// Syntax sample: Swift.
import Foundation
import SwiftUI

/// A documented protocol.
protocol Describable {
  var summary: String { get }
  func describe(prefix: String) -> String
}

enum Level: Int, CaseIterable {
  case low = 1
  case high
  indirect case nested(Level)
}

struct User: Identifiable, Codable, Describable {
  let id: Int
  var name: String
  var tags: [String] = []
  private(set) var level: Level = .low

  var summary: String { "\(name) #\(id)" }

  func describe(prefix: String = "Hello") -> String {
    "\(prefix), \(name)!"
  }

  mutating func rename(to newName: String) {
    name = newName
  }
}

final class Store<Element: Hashable>: ObservableObject {
  @Published private(set) var items: Set<Element> = []
  static let shared = Store<Int>()
  weak var delegate: AnyObject?

  init() {}

  func add(_ item: Element) -> Bool {
    items.insert(item).inserted
  }
}

extension Array where Element == User {
  func names() -> [String] { map(\.name) }
}

actor Counter {
  private var value = 0
  func increment() -> Int { value += 1; return value }
}

struct ContentView: View {
  @State private var count = 0
  @Environment(\.colorScheme) var scheme

  var body: some View {
    VStack(spacing: 8) {
      Text("Count: \(count)").font(.headline)
      Button("Add") { count += 1 }
    }
  }
}

let raw = #"raw "string" \#(1 + 1)"#
let multi = """
  multi-line \(raw)
  """
let numbers = [1, 0xFF, 0b101, 3.5e2, 1_000]
let user: User? = User(id: 1, name: "ada")

if let user, user.id > 0, !user.tags.isEmpty {
  print(user.describe())
} else {
  guard let first = numbers.first else { fatalError("empty") }
  switch first {
  case 1...3: print("low")
  case let value where value > 10: print(value)
  default: break
  }
}

Task { await Counter().increment() }
do {
  try JSONEncoder().encode(user)
} catch {
  print(error)
}
```

## `sample.ts`

Open [sample.ts](sample.ts) directly.

## `sample.tsx`

Open [sample.tsx](sample.tsx) directly. It includes JSX elements and fragments, generic components, type expressions, callbacks, templates, regex literals, classes, and async code.

## `Dockerfile`

```dockerfile
# syntax=docker/dockerfile:1
# Syntax sample: Dockerfile.
ARG NODE_VERSION=22
FROM --platform=linux/amd64 node:${NODE_VERSION}-alpine AS build
LABEL org.opencontainers.image.title="sample" maintainer='someone'
ENV NODE_ENV=production \
    PORT=3000
WORKDIR /app
COPY --chown=node:node package.json bun.lock ./
RUN --mount=type=cache,target=/root/.cache npm ci && \
    npm run build
COPY . .

FROM nginx:stable AS runtime
EXPOSE 3000/tcp
USER node
VOLUME ["/data"]
HEALTHCHECK --interval=30s CMD curl -f http://localhost:$PORT/ || exit 1
ONBUILD RUN echo "child build"
COPY --from=build /app/dist /usr/share/nginx/html
ENTRYPOINT ["nginx", "-g", "daemon off;"]
CMD ["--help"]
```
