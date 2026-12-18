import assert from "node:assert/strict";

const expectedCsp = new Map([
  ["default-src", ["'self'"]],
  ["script-src", ["'self'"]],
  ["style-src", ["'self'"]],
  ["object-src", ["'none'"]],
  ["frame-src", ["'none'"]],
  ["base-uri", ["'none'"]],
  ["connect-src", ["ipc:", "http://ipc.localhost"]],
  ["img-src", ["'self'"]],
]);

const appCommands = [
  "app_info", "sign_in_state", "start_sign_in", "check_again", "cancel_sign_in", "sign_out",
  "open_external_link", "copy_text", "browser_open_url", "relay_start_device_flow", "relay_poll_device_flow",
  "relay_cancel_device_flow", "relay_repositories", "relay_confirm_repository",
  "relay_restore_connection", "relay_disconnect", "relay_list_meetings", "relay_read_meeting",
  "harness_status", "harness_list_runs", "harness_create_run", "harness_get_run",
  "harness_post_message", "harness_stop_run", "harness_respond_approval",
  "harness_subscribe", "harness_unsubscribe", "recording_status", "recording_start",
  "recording_pause", "recording_resume", "recording_stop", "recording_recover",
];
const eventPermissions = ["core:event:allow-listen", "core:event:allow-unlisten"];
const windowPermissions = ["core:window:allow-start-dragging"];
const testCommands = [
  "security_evidence", "plugin:window|title", "plugin:wdio|execute", "plugin:wdio|debug_plugin",
  "plugin:wdio|log_frontend", "plugin:wdio|get_active_window_label", "plugin:wdio|get_window_states",
  "plugin:wdio|list_windows",
];

export function assertCsp(value, packaged = false) {
  assert.equal(typeof value, "string", "Missing CSP");
  const directives = new Map();
  for (const directive of value.split(";").map((part) => part.trim()).filter(Boolean)) {
    const [name, ...sources] = directive.split(/\s+/);
    assert.ok(!directives.has(name), `Duplicate CSP directive: ${name}`);
    const inlineAsset = /^'(?:nonce-[A-Za-z0-9+/_-]+=*|sha(?:256|384|512)-[A-Za-z0-9+/]+=*)'$/;
    directives.set(name, sources.filter((source) =>
      !(packaged && ["script-src", "style-src"].includes(name) && inlineAsset.test(source))));
  }
  assert.deepEqual([...directives.keys()].sort(), [...expectedCsp.keys()].sort(), "CSP directives differ");
  for (const [name, sources] of expectedCsp) {
    assert.deepEqual(directives.get(name).sort(), [...sources].sort(), `CSP ${name} is outside the allowlist`);
  }
}

export function assertReleasePolicy(app, capabilities) {
  assertCsp(app.security?.csp);
  assert.ok(!app.security?.headers, "Unexpected additional release headers");
  assert.deepEqual(app.security?.capabilities, ["main"], "Unexpected capability selection");
  assert.equal(app.windows?.length, 1, "Expected one guarded window");
  assert.equal(app.windows[0].label, "main", "Expected the main window");
  assert.equal(app.windows[0].create, false, "The main window bypasses native creation");
  assert.equal(capabilities.length, 1, "Unexpected release capability count");
  const [main] = capabilities;
  assert.equal(main.identifier, "main");
  assert.deepEqual(main.windows, ["main"]);
  assert.ok(!main.remote && !main.webviews && !main.platforms && main.local !== false, "Unexpected main capability scope");
  const expected = [...appCommands.map((command) => `allow-${command.replaceAll("_", "-")}`), ...eventPermissions, ...windowPermissions];
  assert.deepEqual([...main.permissions].sort(), expected.sort(), "Unexpected release permissions");
}

export function assertPackagedPolicy({ cspHeaders, allowedCommands }) {
  assert.equal(cspHeaders.length, 1, "Expected exactly one CSP response header");
  assertCsp(cspHeaders[0], true);
  const expected = [...appCommands, "plugin:event|listen", "plugin:event|unlisten", "plugin:window|start_dragging", ...testCommands];
  assert.deepEqual([...allowedCommands].sort(), expected.sort(), "Unexpected runtime command grants for main");
}

export function assertReleaseAclManifest(manifests) {
  assert.ok(manifests && typeof manifests === "object" && !Array.isArray(manifests), "Invalid release ACL manifest");
  for (const plugin of ["wdio", "wdio-webdriver"]) {
    assert.ok(!Object.hasOwn(manifests, plugin), `Test plugin ${plugin} appears in the release ACL`);
  }
  const app = manifests["__app-acl__"];
  assert.ok(app?.permissions, "Missing app permissions in the release ACL");
  assert.equal(app.default_permission, null, "Unexpected default app permission in the release ACL");
  assert.deepEqual(app.permission_sets, {}, "Unexpected permission sets in the release ACL");
  const expected = Object.fromEntries(appCommands.map((command) => [`allow-${command.replaceAll("_", "-")}`, command]));
  assert.deepEqual(Object.keys(app.permissions).sort(), Object.keys(expected).sort(), "Unexpected app permissions in the release ACL");
  for (const [permission, command] of Object.entries(expected)) {
    assert.equal(app.permissions[permission].identifier, permission, `Unexpected permission identifier for ${command}`);
    assert.deepEqual(app.permissions[permission].commands, { allow: [command], deny: [] }, `Unexpected ACL commands for ${permission}`);
  }
}
