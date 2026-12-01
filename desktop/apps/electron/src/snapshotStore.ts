import { closeSync, existsSync, openSync, rmSync, statSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import type { SnapshotDay } from "../../desktop/src/data/snapshots";

export const intervalSeconds = 30;
const retentionDays = 30;

export function snapshotDay(date: Date): string {
  const year = date.getFullYear();
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  return [year, month, day].join("-");
}

type Activity = { app: string; title: string };
type RollupRow = { day: string; app: string; title: string; samples: number };

function isRollup(row: Record<string, unknown>): row is RollupRow {
  return typeof row.day === "string" && typeof row.app === "string" &&
    typeof row.title === "string" && typeof row.samples === "number";
}

function projectFor(title: string, projectNames: string[]): string | undefined {
  const tokens = (value: string) => value.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean).join(" ");
  const window = " " + tokens(title) + " ";
  return projectNames.find(name => {
    const key = tokens(name);
    return key && window.includes(" " + key + " ");
  });
}

export function snapshotStore(path: string) {
  let db: DatabaseSync | undefined;
  function open() {
    if (db) return db;
    closeSync(openSync(path, "a", 0o600));
    db = new DatabaseSync(path);
    db.exec("PRAGMA auto_vacuum = FULL; PRAGMA secure_delete = ON;");
    db.exec(
      "CREATE TABLE IF NOT EXISTS snapshots (at INTEGER PRIMARY KEY, app TEXT NOT NULL, title TEXT NOT NULL, text TEXT NOT NULL);" +
      "CREATE TABLE IF NOT EXISTS activity (day TEXT NOT NULL, app TEXT NOT NULL, title TEXT NOT NULL, samples INTEGER NOT NULL, PRIMARY KEY (day, app, title)) WITHOUT ROWID;"
    );
    return db;
  }
  function prune(now: Date) {
    if (!db && !existsSync(path)) return;
    const cutoff = new Date(now.getFullYear(), now.getMonth(), now.getDate() - (retentionDays - 1));
    const database = open();
    database.prepare("DELETE FROM snapshots WHERE at < ?").run(cutoff.getTime());
    database.prepare("DELETE FROM activity WHERE day < ?").run(snapshotDay(cutoff));
  }
  function close() {
    db?.close();
    db = undefined;
  }
  return {
    record(now: Date, activity: Activity, text?: string) {
      const database = open();
      database.exec("BEGIN");
      try {
        if (text !== undefined) {
          database.prepare("INSERT INTO snapshots VALUES (?, ?, ?, ?)").run(now.getTime(), activity.app, activity.title, text);
        }
        database.prepare("INSERT INTO activity VALUES (?, ?, ?, 1) ON CONFLICT DO UPDATE SET samples = samples + 1")
          .run(snapshotDay(now), activity.app, activity.title);
        database.exec("COMMIT");
      } catch (error) {
        database.exec("ROLLBACK");
        throw error;
      }
    },
    prune,
    close,
    bytes: () => existsSync(path) ? statSync(path).size : 0,
    deleteAll() {
      close();
      rmSync(path, { force: true });
      rmSync(path + "-journal", { force: true });
    },
    days(now: Date, names: string[]): SnapshotDay[] {
      prune(now);
      if (!db) return [];
      const projects = [...new Set(names)].sort((a, b) => b.length - a.length);
      const rows = db.prepare("SELECT day, app, title, samples FROM activity ORDER BY day DESC").iterate();
      const days = new Map<string, { apps: Map<string, number>; projects: Map<string, number> }>();
      for (const row of rows) {
        if (!isRollup(row)) continue;
        let day = days.get(row.day);
        if (!day) {
          day = { apps: new Map(), projects: new Map() };
          days.set(row.day, day);
        }
        const seconds = row.samples * intervalSeconds;
        day.apps.set(row.app, (day.apps.get(row.app) ?? 0) + seconds);
        const project = projectFor(row.title, projects);
        if (project) day.projects.set(project, (day.projects.get(project) ?? 0) + seconds);
      }
      const sorted = (counts: Map<string, number>) => [...counts].map(([name, seconds]) => ({ name, seconds }))
        .sort((a, b) => b.seconds - a.seconds || a.name.localeCompare(b.name));
      return [...days].map(([day, totals]) => ({ day, apps: sorted(totals.apps), projects: sorted(totals.projects) }));
    },
  };
}
