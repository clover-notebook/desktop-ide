// Lets this app and the web IDE work together in one session, in both directions, through
// the real relay on this computer. It needs a copy of website-ide with its packages:
//
//   cargo build -p clover-together --example person
//   node crates/together/examples/with-web.mjs ../website-ide target/debug/examples/person

import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { resolve } from "node:path";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";

const [web, program] = process.argv.slice(2).map((path) => resolve(path));
// The relay's own program wants to be started there.
process.chdir(web);
const from = (path) => import(pathToFileURL(`${web}/${path}`));
const { startRelay } = await from("tests/relay.ts");
const { HostSession } = await from("src/together/host.ts");
const { GuestSession } = await from("src/together/guest.ts");
const { SharedFiles } = await from("src/together/document.ts");
const { newHostKeys } = await from("src/together/lock.ts");
const { readInvitation } = await from("src/together/link.ts");
const { newDoc, serialize } = await from("src/model.ts");

const origin = "clover-notebook://desktop";
// Node's own connections name no page, so the relay has to accept that here.
const relay = await startRelay(origin);
const Socket = globalThis.WebSocket;
globalThis.WebSocket = class extends Socket {
  constructor(address, protocols) {
    super(address, { protocols, headers: { origin } });
  }
};

async function until(what, done) {
  const start = Date.now();
  for (;;) {
    const found = done();
    if (found) return found;
    if (Date.now() - start > 10_000) throw Error("never: " + what);
    await new Promise((next) => setTimeout(next, 5));
  }
}

class Desktop {
  state = { about: {}, files: {}, places: [] };
  constructor(...args) {
    this.child = spawn(program, [relay.address, ...args], {
      stdio: ["pipe", "pipe", "inherit"],
      env: { ...process.env, HTTPS_PROXY: "", HTTP_PROXY: "", http_proxy: "", https_proxy: "" },
    });
    createInterface(this.child.stdout).on("line", (line) => {
      this.state = JSON.parse(line);
    });
  }
  do(order, more) {
    this.child.stdin.write(JSON.stringify({ do: order, ...more }) + "\n");
  }
}

class Web {
  now = { name: "Web work", files: [], tabs: [], active: "" };
  on = {
    state: () => {},
    files: () => (this.now = this.session.files.receiveAll(this.now).workspace),
    received: () => (this.now = this.session.files.receive(this.now).workspace),
    places: () => {},
  };
  edit(change) {
    const next = change(this.now);
    this.session.files.send(this.now, next);
    this.now = next;
  }
  write(name, source) {
    this.edit((old) => ({
      ...old,
      files: old.files.map((doc) => (doc.name === name ? { ...doc, source } : doc)),
    }));
  }
  source = (name) => this.now.files.find((doc) => doc.name === name)?.source;
}

const notebook = (...sources) => ({
  ...newDoc("notes.ccnb"),
  cells: sources.map((source, i) => ({ id: `cell${i}`, kind: i ? "code" : "markdown", source })),
});

async function together(desktop, webs) {
  const same = (name, expected) =>
    until(`${name} is ${expected}`, () =>
      desktop.state.files[name] === expected &&
      webs.every((web) => web.source(name) === expected),
    );
  const [web] = webs;
  desktop.do("write", { name: "main.c", text: "int 🍀 = 1;\nend\n" });
  await same("main.c", "int 🍀 = 1;\nend\n");
  // At the same moment, before and after letters that count as two in JavaScript.
  desktop.do("write", { name: "main.c", text: "int 🍀 = 1; // é🎄\nend\n" });
  web.write("main.c", "long 🍀 = 1;\nend\n");
  await same("main.c", "long 🍀 = 1; // é🎄\nend\n");

  // Where both are.
  const text = "long 🍀 = 1; // é🎄\nend\n";
  const { id } = web.now.files.find((doc) => doc.name === "main.c");
  const at = text.indexOf("🎄");
  web.session.moveTo(web.session.files.place({ file: id }, at, at + 2));
  await until("the desktop sees the cursor", () =>
    desktop.state.places.some(({ selected }) => selected === "🎄"),
  );
  const bytes = Buffer.byteLength(text.slice(0, at));
  desktop.do("select", { name: "main.c", anchor: bytes, head: bytes });
  await until("the web sees the cursor", () =>
    web.session.places.some(({ place }) => web.session.files.find(place)?.head === at),
  );
  desktop.do("select", { name: "main.c", anchor: 0, head: Buffer.byteLength(text) });
  await until("the web sees a cursor at the end", () =>
    web.session.places.some(({ place }) => web.session.files.find(place)?.head === text.length),
  );

  // Notebooks, whose cells both change.
  web.edit((old) => ({ ...old, files: [...old.files, notebook("# Notes", "a();", "b();")] }));
  const cells = () =>
    desktop.state.files["notes.ccnb"] && JSON.parse(desktop.state.files["notes.ccnb"]).cells;
  await until("the notebook is there", () => cells()?.length === 3);
  const written = JSON.parse(desktop.state.files["notes.ccnb"]);
  written.cells.push({ kind: "code", source: "c(); // 🍀" });
  written.cells[1].source = "a(1);";
  desktop.do("write", { name: "notes.ccnb", text: JSON.stringify(written) });
  web.edit((old) => ({
    ...old,
    files: old.files.map((doc) =>
      doc.cells ? { ...doc, cells: [doc.cells[2], doc.cells[0], doc.cells[1]] } : doc,
    ),
  }));
  const wanted = "b(); # Notes a(1); c(); // 🍀";
  await until("both have the same cells", () => {
    const here = cells().map(({ source }) => source).join(" ");
    const there = webs.map(({ now }) =>
      now.files.find((doc) => doc.cells)?.cells.map(({ source }) => source).join(" "),
    );
    return here === wanted && there.every((all) => all === wanted);
  });
  const doc = web.now.files.find((doc) => doc.cells);
  assert.deepEqual(
    JSON.parse(serialize(doc)),
    JSON.parse(desktop.state.files["notes.ccnb"]),
  );

  // Windows lines, bytes, another name and a deleted file.
  desktop.do("write", { name: "sub/win.h", text: "one\r\ntwo\r\n" });
  await until("a new file", () => web.source("sub/win.h") === "one\ntwo\n");
  assert.equal(web.now.files.find((doc) => doc.name === "sub/win.h").format.eol, "\r\n");
  web.edit((old) => ({
    ...old,
    files: old.files.map((doc) =>
      doc.name === "sub/win.h" ? { ...doc, name: "win.h" } : doc,
    ),
  }));
  await until("the new name", () => desktop.state.files["win.h"] === "one\r\ntwo\r\n");
  desktop.do("delete", { name: "win.h" });
  await until("it is gone", () => web.source("win.h") === undefined);
  // A long file goes in several pieces.
  const long = "0123456789abcde\n".repeat(40_000);
  desktop.do("write", { name: "long.txt", text: long });
  await same("long.txt", long);
}

async function desktopShares() {
  const desktop = new Desktop("Ada");
  await until("the room is open", () => desktop.state.about.connected);
  const webs = [];
  for (const name of ["Bo", "Cy"]) {
    const web = new Web();
    const invitation = readInvitation(new URL(desktop.state.about.link).hash);
    web.session = new GuestSession(relay.address, invitation, name, web.on);
    const [asking] = await until("someone asks", () =>
      desktop.state.about.asking[0] && desktop.state.about.asking,
    );
    await until("the code", () => web.session.state.phase === "waiting");
    assert.equal(web.session.state.code, asking.code);
    assert.equal(asking.name, name);
    desktop.do("let in", { connection: asking.connection, edit: name === "Bo" });
    await until("in", () => web.session.state.connected);
    webs.push(web);
  }
  assert.equal(webs[0].session.files.name, "Desktop work");
  await until("everyone is known", () => webs[0].session.state.members.length === 3);
  assert.deepEqual(webs[1].session.state.members.map(({ role }) => role), ["edit", "edit", "view"]);
  await together(desktop, webs);
  // Someone who may only look, and then more.
  webs[1].write("main.c", "mine");
  await new Promise((next) => setTimeout(next, 200));
  assert.notEqual(desktop.state.files["main.c"], "mine");
  desktop.do("role", { id: 2 });
  await until("the real file is back", () => webs[1].source("main.c") !== "mine");
  webs[1].write("main.c", "ours");
  await until("it counts now", () => desktop.state.files["main.c"] === "ours");
  desktop.do("stop");
  await until("it is over", () => webs.every(({ session }) => session.state.ending === "ended"));
  desktop.child.kill();
}

async function webShares() {
  const web = new Web();
  const keys = await newHostKeys();
  const files = new SharedFiles();
  web.session = new HostSession(relay.address, keys, files, "Ada", web.on);
  await until("the room is open", () => web.session.state.connected);
  const link = "https://ide.clover-notebook.net/#" + web.session.state.link;
  const desktop = new Desktop("Bo", link);
  const [asking] = await until("someone asks", () => web.session.state.asking[0] && web.session.state.asking);
  await until("the code", () => desktop.state.about.phase === "Waiting");
  assert.equal(desktop.state.about.code, asking.code);
  web.session.letIn(asking.connection, "edit");
  await until("in", () => desktop.state.about.connected);
  await together(desktop, [web]);
  await web.session.stop();
  await until("it is over", () => desktop.state.about.phase === "Over(Ended)");
  desktop.child.kill();
}

try {
  await desktopShares();
  console.log("ok: this app shares, two browsers join");
  await webShares();
  console.log("ok: a browser shares, this app joins");
} finally {
  await relay.stop();
}
process.exit(0);
