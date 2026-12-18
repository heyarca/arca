import assert from "node:assert/strict";
import { test } from "node:test";
import { startTestPostgres } from "../db/test-postgres.ts";

test("forward migration retains service data but a client role cannot see either private table", async () => {
  const pg = await startTestPostgres();
  try {
    await pg.apply("0010_cloud_enrollments");
    await pg.client`INSERT INTO cloud_enrollments (device_id) VALUES ('synthetic-device')`;
    await pg.apply("0014_private_service_tables");
    await pg.client`INSERT INTO arca_now (owner, card) VALUES ('owner@example.invalid', '{"title":"fixture"}'::jsonb)`;
    assert.equal((await pg.client`SELECT device_id FROM cloud_enrollments`).length, 1);
    assert.equal((await pg.client`SELECT card FROM arca_now`).length, 1);
    await pg.client`CREATE ROLE fixture_client NOLOGIN NOBYPASSRLS`;
    await pg.client`GRANT SELECT ON arca_now, cloud_enrollments TO fixture_client`;
    await pg.client.begin(async tx => {
      await tx`SET LOCAL ROLE fixture_client`;
      assert.equal((await tx`SELECT card FROM arca_now`).length, 0);
      assert.equal((await tx`SELECT device_id FROM cloud_enrollments`).length, 0);
    });
  } finally {
    await pg.close();
  }
});
