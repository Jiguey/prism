import { convertFileSrc } from "@tauri-apps/api/core";

/** Converts a resolved absolute icon path (from the Rust backend) into a
 * webview-displayable `src`, or `null` if there's nothing to show — the
 * icon theme lookup failed to resolve it. Callers should render a
 * placeholder for `null`, not fail. */
export function iconSrc(path: string | null): string | null {
  return path ? convertFileSrc(path) : null;
}
