/**
 * Pure logic for Mode Produksi Otomatis (group production foreman).
 * The Rust backend (windows/src-tauri/src/group_engine.rs) mirrors
 * parseProductionReport / fillProductionTemplate exactly; keep both in
 * sync. This module is unit-tested in Node (src/tests/production.test.ts).
 */

export interface ProductionReport {
  progress: string;
  /** "done" | "continue" | "failed" | "needs_check" | null */
  status: string | null;
  items: string[];
  link: string | null;
  next: string;
}

function cleanLine(raw: string): string {
  return raw
    .trim()
    .replace(/^[-*>#\s]+/, "")
    .replace(/^\d+[.)]\s*/, "")
    .replace(/\*\*/g, "")
    .trim();
}

function extractDriveUrl(text: string): string | null {
  const url = text.match(/https?:\/\/(?:drive|docs)\.google\.com\/[^\s)>\]]+/i);
  return url ? url[0].replace(/[.,;]+$/, "") : null;
}

function classifyStatus(val: string): string | null {
  const v = val.toLowerCase();
  // Negasi dan "perlu cek" WAJIB dicek sebelum kata selesai/done:
  // "belum selesai", "tidak berhasil", "incomplete", "undone" dan
  // "not done" semuanya mengandung kata selesai/done/complete tetapi
  // artinya justru belum selesai.
  if (/perlu cek|needs[ _-]?check|tidak jelas|ragu/.test(v)) return "needs_check";
  if (
    /belum (selesai|tuntas|berhasil|done|complete)|tidak (selesai|tuntas)|not (done|complete|completed|finished)|incomplete|undone|unfinished/.test(v)
  )
    return "continue";
  if (/tidak berhasil|unsuccessful|gagal|failed|failure|error/.test(v)) return "failed";
  if (/selesai|tuntas|\bdone\b|complete|completed|berhasil|finished/.test(v)) return "done";
  if (/lanjut|continue|belum|proses|in progress|ongoing/.test(v)) return "continue";
  return null;
}

export function parseProductionReport(text: string): ProductionReport {
  const out: ProductionReport = { progress: "", status: null, items: [], link: null, next: "" };
  for (const rawLine of (text || "").split(/\r?\n/)) {
    const line = cleanLine(rawLine);
    const m = line.match(/^(PROGRES|PROGRESS|STATUS|ITEM|LINK|BERIKUTNYA|NEXT)\s*[:：-]\s*(.+)$/i);
    if (m) {
      const key = m[1].toUpperCase();
      // Nilai diambil dari string asli sesudah pemisah pertama (termasuk
      // pemisah " - "), jadi label tidak terpotong di ":" berikutnya dan
      // URL tidak berubah jadi huruf besar.
      const val = m[2].trim();
      if (key === "PROGRES" || key === "PROGRESS") out.progress = val;
      else if (key === "ITEM") {
        if (val) out.items.push(val);
      } else if (key === "LINK") {
        // Hanya URL drive.google.com/docs.google.com yang sah; teks
        // non-URL atau URL situs lain dianggap tanpa link.
        const url = extractDriveUrl(val);
        if (url) out.link = url;
      } else if (key === "BERIKUTNYA" || key === "NEXT") out.next = val;
      else if (key === "STATUS") {
        // STATUS tak dikenal tidak menimpa status valid sebelumnya.
        const classified = classifyStatus(val);
        if (classified) out.status = classified;
      }
      // Baris baku (termasuk PROGRES) tidak pernah dipanen URL-nya:
      // link hanya dari baris LINK atau baris bebas.
      continue;
    }
    if (!out.link) {
      out.link = extractDriveUrl(line);
    }
  }
  return out;
}

export function fillProductionTemplate(
  template: string,
  vars: { item: string; nomor: number; target: number; folder: string; progres: string }
): string {
  return (template || "")
    .replace(/\{item\}/g, vars.item)
    .replace(/\{nomor\}/g, String(vars.nomor))
    .replace(/\{target\}/g, String(vars.target))
    .replace(/\{folder\}/g, vars.folder)
    .replace(/\{progres\}/g, vars.progres);
}

/** Index of next worker in rotation, skipping excluded indexes. -1 if none. */
export function nextWorkerIndex(total: number, afterIndex: number, excluded: number[]): number {
  if (total <= 0) return -1;
  for (let step = 1; step <= total; step++) {
    const idx = (((afterIndex + step) % total) + total) % total;
    if (!excluded.includes(idx)) return idx;
  }
  return -1;
}
