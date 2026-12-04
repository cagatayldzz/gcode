// Syntax sample: TSX.
import React, { useEffect, useState, type ReactNode } from "react";
import { Icons } from "./icons";

interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  label: string;
  count?: number;
  icon?: ReactNode;
  onPress?: (event: React.MouseEvent<HTMLButtonElement>) => void;
}

type ListProps<T> = { items: readonly T[]; render: (item: T, index: number) => ReactNode };

function List<T extends { id: string }>({ items, render }: ListProps<T>) {
  return (
    <ul className="list">
      {items.map((item, index) => (
        <li key={item.id}>{render(item, index)}</li>
      ))}
    </ul>
  );
}

export function Button({ label, count = 0, icon, onPress, ...rest }: ButtonProps) {
  const [pressed, setPressed] = useState<boolean>(false);

  useEffect(() => {
    document.title = `${label} (${count})`;
    return () => void (document.title = "");
  }, [label, count]);

  return (
    <>
      <button
        type="button"
        className={pressed ? "btn btn-active" : "btn"}
        aria-pressed={pressed}
        data-count={count}
        onClick={(event) => {
          setPressed((value) => !value);
          onPress?.(event);
        }}
        {...rest}
      >
        {icon ?? <Icons.Plus size={16} />}
        <span style={{ marginLeft: 4 }}>{label}</span>
        {count > 0 && <b>{count}</b>}
      </button>
      {/* A JSX comment. */}
      <List items={[{ id: "a" }, { id: "b" }]} render={(item) => <em>{item.id}</em>} />
    </>
  );
}

export default function App(): JSX.Element {
  return <Button label="Save &amp; close" count={3} disabled />;
}

/** Build a label from a numeric state and an escaped separator. */
export enum State {
  Pending = 0,
  Ready = 1,
}

type Result<T> = { ok: true; value: T } | { ok: false; reason: string };
type Field<T> = { readonly [K in keyof T]?: T[K] };
type Unwrap<T> = T extends Promise<infer Value> ? Value : never;

const LIMIT = 0xff;
const pattern = /^(?<word>[a-z]+)\d?$/iu;
const stringify = <T,>(value: T) => `${String(value)}\n`;

export class Store {
  #state = State.Pending;

  get ready(): boolean {
    return this.#state === State.Ready;
  }

  async update(value: unknown): Promise<Result<string>> {
    try {
      const label = await Promise.resolve(String(value ?? ""));
      if (!pattern.test(label) || label.length > LIMIT) {
        throw new Error("Invalid label");
      }
      this.#state = State.Ready;
      return { ok: true, value: label };
    } catch (error) {
      return { ok: false, reason: String(error) };
    }
  }
}

export function Preview() {
  const labels = ["alpha", "beta"] as const;
  let index = 0;
  index += 1;
  const current = labels[index] ?? null;
  const settings = { enabled: true } satisfies Field<{ enabled: boolean }>;
  return (
    <section data-enabled={settings.enabled}>
      Status &amp; details
      <Icons.Plus size={LIMIT & 15} />
      <List items={[{ id: "preview" }]} render={({ id }) => (
        <output data-id={id}>{current?.toUpperCase() ?? stringify(State.Pending)}</output>
      )} />
    </section>
  );
}
