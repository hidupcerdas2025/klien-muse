import { test } from "node:test";
import assert from "node:assert/strict";
import {
  parseProductionReport,
  fillProductionTemplate,
  nextWorkerIndex,
} from "../shared/production";

test("parse storyboard report with items", () => {
  const r = parseProductionReport(
    [
      "PROGRES: storyboard 3 dari 3 masuk folder siap-produksi",
      "ITEM: 01-pembuka — hook pagi",
      "- ITEM: 02-isi — tips hemat",
      "**ITEM:** 03-penutup — ajakan simpan",
      "STATUS: selesai",
      "BERIKUTNYA: produksi video 01",
    ].join("\n")
  );
  assert.equal(r.status, "done");
  assert.equal(r.items.length, 3);
  assert.match(r.progress, /3 dari 3/);
  assert.match(r.next, /video 01/);
});

test("parse video report with drive link", () => {
  const r = parseProductionReport(
    "PROGRES: video 01 selesai\nSTATUS: selesai\nLINK: https://drive.google.com/file/d/abc/view?usp=sharing"
  );
  assert.equal(r.status, "done");
  assert.equal(r.link, "https://drive.google.com/file/d/abc/view?usp=sharing");
});

test("link found anywhere, status continue/failed/needs_check", () => {
  assert.equal(
    parseProductionReport("hasil di https://drive.google.com/drive/folders/xyz ya").link,
    "https://drive.google.com/drive/folders/xyz"
  );
  assert.equal(parseProductionReport("STATUS: lanjut, baru 50%").status, "continue");
  assert.equal(parseProductionReport("STATUS: gagal upload").status, "failed");
  assert.equal(parseProductionReport("STATUS: perlu cek folder").status, "needs_check");
  assert.equal(parseProductionReport("halo saja").status, null);
});

test("template placeholders", () => {
  assert.equal(
    fillProductionTemplate("Buat {item} nomor {nomor}/{target} di {folder}. {progres}", {
      item: "01-pembuka",
      nomor: 1,
      target: 5,
      folder: "Produksi",
      progres: "PROGRES: mulai",
    }),
    "Buat 01-pembuka nomor 1/5 di Produksi. PROGRES: mulai"
  );
});

test("worker rotation skips excluded, wraps, anti-double", () => {
  assert.equal(nextWorkerIndex(3, -1, []), 0);
  assert.equal(nextWorkerIndex(3, 0, []), 1);
  assert.equal(nextWorkerIndex(3, 0, [1]), 2);
  assert.equal(nextWorkerIndex(3, 2, []), 0);
  assert.equal(nextWorkerIndex(2, 0, [0, 1]), -1);
  assert.equal(nextWorkerIndex(0, -1, []), -1);
});

test("negasi status bukan done", () => {
  assert.equal(parseProductionReport("STATUS: belum selesai").status, "continue");
  assert.equal(parseProductionReport("STATUS: tidak selesai").status, "continue");
  assert.equal(parseProductionReport("STATUS: tidak berhasil").status, "failed");
  assert.equal(parseProductionReport("STATUS: belum berhasil").status, "continue");
  assert.equal(parseProductionReport("STATUS: incomplete").status, "continue");
  assert.equal(parseProductionReport("STATUS: not done").status, "continue");
  assert.equal(parseProductionReport("STATUS: undone").status, "continue");
  assert.equal(parseProductionReport("STATUS: selesai tapi perlu cek").status, "needs_check");
  assert.equal(parseProductionReport("STATUS: perlu cek, katanya selesai").status, "needs_check");
});

test("status tak dikenal tidak menimpa status valid sebelumnya", () => {
  const r = parseProductionReport("STATUS: selesai\nSTATUS: entahlah");
  assert.equal(r.status, "done");
  assert.equal(parseProductionReport("STATUS: entahlah").status, null);
});

test("pemisah strip mengambil nilai asli utuh", () => {
  const r = parseProductionReport(
    [
      "ITEM - 01-pembuka: Hook Pagi Hari",
      "LINK - https://drive.google.com/file/d/AbC123/view?usp=sharing",
      "STATUS - selesai",
    ].join("\n")
  );
  assert.deepEqual(r.items, ["01-pembuka: Hook Pagi Hari"]);
  assert.equal(r.link, "https://drive.google.com/file/d/AbC123/view?usp=sharing");
  assert.equal(r.status, "done");
});

test("link wajib URL Drive/Docs, teks lain tanpa link", () => {
  assert.equal(parseProductionReport("LINK: belum ada").link, null);
  assert.equal(parseProductionReport("LINK: https://example.com/file/abc").link, null);
  assert.equal(
    parseProductionReport("LINK: lihat https://docs.google.com/document/d/xyz/edit ya").link,
    "https://docs.google.com/document/d/xyz/edit"
  );
});

test("URL di baris PROGRES tidak dipanen jadi link", () => {
  const r = parseProductionReport(
    "PROGRES: mengunggah ke https://drive.google.com/file/d/abc/view\nSTATUS: lanjut"
  );
  assert.equal(r.link, null);
  assert.equal(r.status, "continue");
});
