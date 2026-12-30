import { invoke } from "@tauri-apps/api/core";

// ── Types (mirror src-tauri/src/modules_impl/notes.rs) ──────────────────

export interface NoteMeta {
  slug: string;
  title: string;
  protected: boolean;
  modified: number;
  size: number;
}

export interface CommandEntry {
  id: string;
  title: string;
  tags: string[];
  description: string | null;
  /** Never executed by Prism: copy-only. */
  command: string;
  placeholders: string[];
}

export interface SearchHit {
  slug: string;
  title: string;
  snippet: string;
}

/** Payload of `Module::popover_state` for the notes widget. */
export interface NotesPopoverState {
  commands: CommandEntry[];
  notes: NoteMeta[];
}

export type SaveState = "saved" | "dirty" | "saving" | "error";

const AUTOSAVE_MS = 800;

// ── Placeholder / copy helpers (shared by the page and the popover) ─────

/** Last value entered per placeholder name, remembered for the session. */
const remembered = new Map<string, string>();

/**
 * Replace every `{{name}}` in `command`, asking for each value with
 * `prompt()`. Returns `null` when the user cancels any prompt.
 */
export function substitutePlaceholders(entry: CommandEntry): string | null {
  let out = entry.command;
  for (const name of entry.placeholders) {
    const value = prompt(`Value for {{${name}}}`, remembered.get(name) ?? "");
    if (value === null) return null;
    remembered.set(name, value);
    out = out.replace(new RegExp(`\\{\\{\\s*${escapeRegExp(name)}\\s*\\}\\}`, "g"), value);
  }
  return out;
}

function escapeRegExp(s: string) {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

async function writeClipboard(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // Older webviews without the async clipboard API.
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    let ok = false;
    try {
      ok = document.execCommand("copy");
    } finally {
      ta.remove();
    }
    return ok;
  }
}

/**
 * Prompt for placeholders, then copy the command text to the clipboard.
 * Resolves `true` when something was copied. Nothing is ever executed.
 */
export async function copyCommand(entry: CommandEntry): Promise<boolean> {
  const text = substitutePlaceholders(entry);
  if (text === null) return false;
  return writeClipboard(text);
}

/** Case-insensitive filter over title, tags, description and command text. */
export function filterCommands(list: CommandEntry[], query: string): CommandEntry[] {
  const q = query.trim().toLowerCase();
  if (!q) return list;
  return list.filter(
    (c) =>
      c.title.toLowerCase().includes(q) ||
      c.tags.some((t) => t.toLowerCase().includes(q)) ||
      (c.description ?? "").toLowerCase().includes(q) ||
      c.command.toLowerCase().includes(q),
  );
}

export function listCommands() {
  return invoke<CommandEntry[]>("notes_commands");
}

// ── Store ───────────────────────────────────────────────────────────────

class NotesStore {
  notes = $state<NoteMeta[]>([]);
  commands = $state<CommandEntry[]>([]);
  loading = $state(false);
  error = $state<string | null>(null);

  /** Currently open note. */
  selected = $state<string | null>(null);
  content = $state("");
  saveState = $state<SaveState>("saved");

  private timer: ReturnType<typeof setTimeout> | null = null;
  private pending: { slug: string; content: string } | null = null;

  get selectedMeta() {
    return this.notes.find((n) => n.slug === this.selected) ?? null;
  }

  private fail(err: unknown) {
    this.error = err instanceof Error ? err.message : String(err);
  }

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.notes = await invoke<NoteMeta[]>("notes_list");
      if (this.selected && !this.notes.some((n) => n.slug === this.selected)) {
        this.selected = null;
        this.content = "";
      }
      if (!this.selected && this.notes.length) await this.select(this.notes[0].slug);
    } catch (err) {
      this.fail(err);
    } finally {
      this.loading = false;
    }
  }

  async loadCommands() {
    try {
      this.commands = await listCommands();
    } catch (err) {
      this.fail(err);
    }
  }

  async select(slug: string) {
    await this.flush();
    this.error = null;
    try {
      const content = await invoke<string>("notes_read", { slug });
      this.selected = slug;
      this.content = content;
      this.saveState = "saved";
      if (slug === "Commands") await this.loadCommands();
    } catch (err) {
      this.fail(err);
    }
  }

  /** Called on every keystroke; writes AUTOSAVE_MS after typing stops. */
  edit(content: string) {
    if (!this.selected) return;
    this.content = content;
    this.saveState = "dirty";
    this.pending = { slug: this.selected, content };
    if (this.timer) clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.flush(), AUTOSAVE_MS);
  }

  /** Write any pending edit now (selection change, unmount). */
  async flush() {
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    const p = this.pending;
    if (!p) return;
    this.pending = null;
    this.saveState = "saving";
    try {
      await invoke("notes_write", { slug: p.slug, content: p.content });
      // A newer edit may have queued meanwhile; only report saved if not.
      if (!this.pending) this.saveState = "saved";
      await this.refreshList();
      if (p.slug === "Commands") await this.loadCommands();
    } catch (err) {
      this.saveState = "error";
      this.fail(err);
    }
  }

  private async refreshList() {
    try {
      this.notes = await invoke<NoteMeta[]>("notes_list");
    } catch (err) {
      this.fail(err);
    }
  }

  async create(title: string) {
    this.error = null;
    try {
      const meta = await invoke<NoteMeta>("notes_create", { title });
      await this.refreshList();
      await this.select(meta.slug);
      return meta;
    } catch (err) {
      this.fail(err);
      return null;
    }
  }

  async remove(slug: string) {
    this.error = null;
    try {
      if (this.pending?.slug === slug) {
        // Discard the unsaved edit of the note being deleted.
        this.pending = null;
        if (this.timer) clearTimeout(this.timer);
      }
      await invoke("notes_delete", { slug });
      if (this.selected === slug) {
        this.selected = null;
        this.content = "";
        this.saveState = "saved";
      }
      await this.load();
    } catch (err) {
      this.fail(err);
    }
  }

  async rename(slug: string, newTitle: string) {
    await this.flush();
    this.error = null;
    try {
      const meta = await invoke<NoteMeta>("notes_rename", { slug, newTitle });
      await this.refreshList();
      await this.select(meta.slug);
    } catch (err) {
      this.fail(err);
    }
  }

  async addCommand(title: string, tags: string[], description: string | null, command: string) {
    await this.flush();
    this.error = null;
    try {
      await invoke("notes_add_command", { title, tags, description, command });
      await this.afterCommandsChange();
      return true;
    } catch (err) {
      this.fail(err);
      return false;
    }
  }

  async deleteCommand(id: string) {
    await this.flush();
    this.error = null;
    try {
      await invoke("notes_delete_command", { id });
      await this.afterCommandsChange();
    } catch (err) {
      this.fail(err);
    }
  }

  /** Commands.md changed on disk: refresh the parsed list and raw text. */
  private async afterCommandsChange() {
    await this.loadCommands();
    await this.refreshList();
    if (this.selected === "Commands") {
      this.content = await invoke<string>("notes_read", { slug: "Commands" });
      this.saveState = "saved";
    }
  }

  search(query: string) {
    return invoke<SearchHit[]>("notes_search", { query });
  }
}

export const notes = new NotesStore();
