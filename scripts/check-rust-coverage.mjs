// Проверяет покрытие Rust по порогам критичных модулей.
// Использование: bun scripts/check-rust-coverage.mjs [путь-к-summary.json]
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
let raw = null;
const input = process.argv[2];
if (input) {
  raw = readFileSync(input, "utf8");
} else {
  const run = spawnSync(
    "cargo",
    [
      "llvm-cov",
      "--locked",
      "--manifest-path",
      path.join(root, "src-tauri/Cargo.toml"),
      "--json",
      "--summary-only",
    ],
    {
      cwd: root,
      encoding: "utf8",
      maxBuffer: 256 * 1024 * 1024,
      stdio: ["ignore", "pipe", "inherit"],
    },
  );
  if (run.status !== 0) process.exit(run.status ?? 1);
  raw = run.stdout;
}

const report = JSON.parse(raw);
const totals = report.data?.[0]?.totals?.lines;
const files = new Map(
  (report.data?.[0]?.files ?? []).map((file) => [
    path.relative(root, file.filename).replaceAll(path.sep, "/"),
    file.summary.lines.percent,
  ]),
);

const thresholds = {
  overall: 77,
  "src-tauri/src/core/checks.rs": 90,
  "src-tauri/src/core/relay.rs": 89.5,
  "src-tauri/src/core/proxy.rs": 93,
  "src-tauri/src/core/tools.rs": 92,
  "src-tauri/src/model.rs": 88,
  "src-tauri/src/core/cleanup.rs": 85,
  "src-tauri/src/core/autostart.rs": 93,
  "src-tauri/src/core/config.rs": 81,
  "src-tauri/src/core/mod.rs": 72,
  "src-tauri/src/core/service.rs": 69,
  "src-tauri/src/core/apps.rs": 48,
};

let failed = false;
const rows = [
  ["overall", totals.percent, thresholds.overall],
  ...Object.entries(thresholds)
    .filter(([name]) => name !== "overall")
    .map(([name, minimum]) => [name, files.get(name), minimum]),
];
for (const [name, percent, minimum] of rows) {
  const value = percent ?? 0;
  const ok = value >= minimum;
  if (!ok) failed = true;
  console.log(
    `${ok ? "ok  " : "FAIL"} ${name.padEnd(38)} ${value.toFixed(2).padStart(6)}%  порог ${minimum}%`,
  );
}
if (failed) {
  console.error("Покрытие Rust ниже порога.");
  process.exit(1);
}
