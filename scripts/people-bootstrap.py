#!/usr/bin/env python3
"""Regenerates lib/people/schema-bootstrap.ts from drizzle/0008_people.sql.

Run from the repo root after editing the people tables and re-running
`npx drizzle-kit generate`. Each statement is rewritten to be idempotent
(IF NOT EXISTS, guarded ADD CONSTRAINT) so the runtime bootstrap can run on a
database that already has some or all of it.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SQL = ROOT / "drizzle" / "0008_people.sql"
OUT = ROOT / "lib" / "people" / "schema-bootstrap.ts"


def idempotent(stmt: str) -> str:
    s = stmt.replace('CREATE TABLE "', 'CREATE TABLE IF NOT EXISTS "')
    s = s.replace('CREATE INDEX "', 'CREATE INDEX IF NOT EXISTS "')
    s = s.replace('CREATE UNIQUE INDEX "', 'CREATE UNIQUE INDEX IF NOT EXISTS "')
    s = re.sub(r'ADD COLUMN "', 'ADD COLUMN IF NOT EXISTS "', s)
    m = re.match(r'ALTER TABLE "(\w+)" ADD CONSTRAINT "(\w+)" (.*);$', s, re.S)
    if m:
        table, name, rest = m.groups()
        s = (
            "DO $$ BEGIN\n"
            f"  IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = '{name}') THEN\n"
            f'    ALTER TABLE "{table}" ADD CONSTRAINT "{name}" {rest};\n'
            "  END IF;\nEND $$;"
        )
    return s


def main() -> int:
    stmts = [s.strip() for s in SQL.read_text().split("--> statement-breakpoint") if s.strip()]
    current = OUT.read_text()
    start = current.index("export const PEOPLE_SCHEMA_STATEMENTS")
    end = current.index("];", start) + 2
    body = ",\n".join("  `" + idempotent(s).replace("`", "\\`") + "`" for s in stmts)
    block = f"export const PEOPLE_SCHEMA_STATEMENTS: readonly string[] = [\n{body},\n];"
    updated = current[:start] + block + current[end:]
    if "--check" in sys.argv:
        if updated != current:
            print("lib/people/schema-bootstrap.ts is out of date; run scripts/people-bootstrap.py", file=sys.stderr)
            return 1
        return 0
    OUT.write_text(updated)
    print(f"wrote {len(stmts)} statements to {OUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
