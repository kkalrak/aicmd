const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const tag = process.argv[2];
const log = msg => fs.appendFileSync(process.env.AICMD_PROBE, tag + " " + msg + "\n");
const child = require("node:child_process").spawn(process.env.AICMD_EXE, [process.env.AICMD_MODE]);
const lines = require("node:readline").createInterface({input:child.stdout})[Symbol.asyncIterator]();
let id = 0;
async function rpc(method, params) {
    child.stdin.write(JSON.stringify({jsonrpc:"2.0",id:++id,method,params})+"\n");
    const r = JSON.parse((await lines.next()).value);
    assert.equal(r.id,id);
    return r.result;
}
async function call(name,args={},fail=false) {
    const r=await rpc("tools/call",{name,arguments:args});
    if (Boolean(r.isError)!==fail) throw Error(name+" "+r.content[0].text?.slice(0,200));
    log(name+(fail?" rejected":""));
    if (r.content[0].type==="image") return Buffer.from(r.content[0].data,"base64");
    return JSON.parse(r.content[0].text);
}
const server=http.createServer((req,res)=>{
    res.setHeader("Content-Type","text/html; charset=utf-8");
    res.end('<title>'+tag+'</title><body style="height:3000px"><h1>'+tag+'</h1>'+
      '<input id="field" onkeydown="if(event.key===\'Enter\')document.title=\'pressed\'">'+
      '<button id="go" onclick="document.querySelector(\'h1\').innerText=document.querySelector(\'input\').value">Go</button></body>');
});
async function run() {
    assert.equal(process.env.AICMD_MODE,"--mcp-browser");
    assert.match((await rpc("initialize",{protocolVersion:"2024-11-05"})).instructions,/WebView2/);
    const list=(await rpc("tools/list",{})).tools;
    assert.equal(list.length,11);
    assert(list.every(t=>t.name.startsWith("browser_")));
    await call("shell_run",{command:"echo no"},true);
    await call("browser_navigate",{url:"file:///invalid"},true);
    await new Promise(resolve=>server.listen(0,"127.0.0.1",resolve));
    const url="http://127.0.0.1:"+server.address().port+"/";
    await call("browser_navigate",{url});
    await call("browser_wait",{selector:"h1",text:tag,timeout_ms:5000});
    const page=await call("browser_read");
    assert.equal(page.title,tag);
    assert(page.elements.some(e=>e.selector==="#go"));
    await call("browser_fill",{selector:"#field",text:tag+" 한글"});
    await call("browser_key",{key:"Enter"});
    assert.equal((await call("browser_read")).title,"pressed");
    await call("browser_click",{selector:"#go"});
    await call("browser_wait",{text:tag+" 한글",timeout_ms:3000});
    await call("browser_wait",{selector:"#missing",timeout_ms:200},true);
    assert((await call("browser_scroll",{pixels:250})).y>0);
    const image=await call("browser_screenshot");
    assert(image.length>1000 && image[0]===255 && image[1]===216);
    await call("browser_history",{action:"reload"});
    await new Promise(resolve=>setTimeout(resolve,600));
    assert.equal((await call("browser_read")).title,tag);
    log("READY");
    const other=tag==="first"?"second":"first";
    for(let n=0;n<200&&!fs.readFileSync(process.env.AICMD_PROBE,"utf8").includes(other+" READY");n++)
        await new Promise(resolve=>setTimeout(resolve,100));
    assert(fs.readFileSync(process.env.AICMD_PROBE,"utf8").includes(other+" READY"));
    assert.equal((await call("browser_evaluate",{expression:"document.title"})).value,tag);
    assert.equal((await call("browser_read")).url,url);
    log("PASS");
}
run().catch(e=>log("FAIL "+e.stack)).finally(()=>{child.stdin.end();server.close()});
