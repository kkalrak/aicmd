// Run via Test-Input.ps1. The left side acts as an interactive mouse client.
const fs = require("node:fs");
if (process.argv[2] === "mouse") {
  process.stdin.setRawMode(true);
  process.stdout.write("\x1b[?1003h\x1b[?1006h\r\nMouse test ready\r\n");
  process.stdin.on("data", data => {
    if (data.includes(113)) {
      process.stdout.write("\x1b[?1003l\x1b[?1006l\r\nDone\r\n");
      process.exit(0);
    }
    process.stdout.write("INPUT " + JSON.stringify(data.toString()) + "\r\n");
  });
} else {
  const assert = require("node:assert/strict");
  const child = require("node:child_process").spawn(process.env.AICMD_EXE, ["--mcp"]);
  const lines = require("node:readline").createInterface({input:child.stdout})[Symbol.asyncIterator]();
  const log = msg => fs.appendFileSync(process.env.AICMD_PROBE, msg + "\n");
  let id = 0;
  async function call(name, args = {}) {
    child.stdin.write(JSON.stringify({jsonrpc:"2.0", id:++id, method:"tools/call",params:{name,arguments:args}})+"\n");
    const r=JSON.parse((await lines.next()).value).result;
    const data=JSON.parse(r.content[0].text);
    if(data.error) throw new Error(data.error);
    log([name, data.event, data.ready, data.exit, data.screen.mouse, data.screen.lines.filter(x=>x.length).slice(-3).join(" / ")].join(" "));
    return data;
  }
  async function test() {
    await call("shell_screen");
    await call("shell_type",{text:"'input-result-' + (7*6)"});
    let r=await call("shell_key",{key:"enter"});
    assert.equal(r.exit,0);
    assert.ok(r.screen.lines.includes("input-result-42"));
    r=await call("shell_run",{command:"Start-Sleep -Milliseconds 4400; 'finished-45'"});
    assert.equal(r.event,"completed");
    assert.ok(r.output.includes("finished-45"));
    r=await call("shell_run",{command:"Start-Sleep -Milliseconds 1200; Write-Host 'phase-one'; Start-Sleep -Milliseconds 1100; cmd /c exit 7",timeout_ms:400});
    assert.equal(r.event,"timeout");
    assert.ok(r.running);
    const {command_id,revision}=r;
    r=await call("shell_wait",{command_id,until:"change",revision,timeout_ms:4000});
    assert.equal(r.event,"changed");
    assert.ok(r.output.includes("phase-one"));
    r=await call("shell_wait",{command_id,timeout_ms:4000});
    assert.equal(r.event,"completed");
    assert.equal(r.exit,7);
    r=await call("shell_wait",{until:"change",revision,timeout_ms:500});
    assert.equal(r.event,"changed");
    r=await call("shell_wait",{until:"change",revision:r.revision,timeout_ms:200});
    assert.equal(r.event,"timeout");
    r=await call("shell_run",{command:"node .\\Test-Input.js mouse",timeout_ms:1500});
    assert.ok(r.running);
    assert.notEqual(r.screen.mouse,"off");
    for (const [action,expected] of [["click","<0;4;3M"],["drag","<32;8;3M"],["scroll_down","<65;4;3M"]]) {
      r=await call("shell_mouse",{action,x:4,y:3,to_x:8,to_y:3});
      assert.ok(r.screen.lines.join("").includes(expected),expected);
    }
    await call("shell_type",{text:"q"});
    r=await call("shell_read");
    assert.equal(r.ready,true);
    assert.equal(r.exit,0);
    r=await call("shell_run",{command:"cmd /c exit 7"});
    assert.equal(r.exit,7);
    log("PASS");
  }
  test().catch(e=>log("FAIL "+e.stack)).finally(()=>child.stdin.end());
}
