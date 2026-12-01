import { app, BrowserWindow } from "electron";
import fs from "node:fs/promises";
const root = process.argv[2];
if (!root) throw new Error("Usage: electron e2e/roomy-snapshot.cjs <output-directory>");
const url = "http://127.0.0.1:1420/?roomy-running#ui-fixture";
async function js(win, code) { return win.webContents.executeJavaScript(code); }
async function ready(win, thread) {
  await js(win, `new Promise((resolve, reject) => { const start=Date.now(); const check=()=> { const item=[...document.querySelectorAll('button')].find(b => b.textContent?.includes('${thread}')); if (item && document.querySelector('[data-fixture]')) resolve(true); else if(Date.now()-start>15000) reject(new Error('fixture timeout')); else setTimeout(check, 50); }; check(); })`);
  await js(win, `([...document.querySelectorAll('button')].find(b => b.textContent?.includes('${thread}'))).click()`);
  await js(win, `new Promise(resolve => { const check=()=> document.querySelector('.composer .model-picker-button') ? resolve(true) : setTimeout(check, 50); check(); })`);
}
async function screenshot(win, name) {
  await new Promise(resolve => setTimeout(resolve, 300));
  const geometry = await js(win, `(() => { const composer=document.querySelector('.composer'); const controls=[...composer.querySelectorAll('button')]; const box=x=>{const r=x.getBoundingClientRect();return {x:r.x,y:r.y,width:r.width,height:r.height,right:r.right}};return {viewport:innerWidth,sidebarWidth:getComputedStyle(document.querySelector('.shell')).getPropertyValue('--sidebar-width').trim(),composer:box(composer),field:box(composer.querySelector('textarea:not([hidden])')),fieldStyle:{resize:getComputedStyle(composer.querySelector('textarea:not([hidden])')).resize,fontSize:getComputedStyle(composer.querySelector('textarea:not([hidden])')).fontSize},controls:controls.map(x=>({name:x.getAttribute('aria-label')||x.textContent.trim(),...box(x)})),status:document.querySelector('.composer-status-row')?.textContent,statusControls:[...document.querySelectorAll('.composer-status-row button')].map(x=>({name:x.textContent,...box(x)})),overflow:document.documentElement.scrollWidth>innerWidth,clipped:[...controls,...document.querySelectorAll('.composer-status-row button')].some(x=>{const r=x.getBoundingClientRect();return r.left<0||r.right>innerWidth})};})()`);
  const image=await win.webContents.capturePage(); await fs.writeFile(`${root}/${name}.png`, image.toPNG());
  console.log(name, JSON.stringify(geometry));
  if (geometry.clipped || geometry.overflow || geometry.fieldStyle.resize !== "none" || geometry.fieldStyle.fontSize !== "16px") {
    throw new Error(`${name}: composer layout, grip, or typography regression`);
  }
  const expectedSidebar = name.includes("sidebar-200") ? 200 : name.includes("sidebar-420") ? 420 : null;
  if (expectedSidebar !== null && Math.abs(parseFloat(geometry.sidebarWidth) - expectedSidebar) > 2) {
    throw new Error(`${name}: sidebar did not reach requested width`);
  }
  if (name.includes("running-draft") && !["Stop task", "Queue message", "Send now"].every(label => geometry.statusControls.some(item => item.name === label))) {
    throw new Error(`${name}: missing running task action`);
  }
}
app.whenReady().then(async () => {
  await fs.mkdir(root, { recursive: true });
  const win=new BrowserWindow({title:"Arca Roomy visual fixture",width:1240,height:820,show:true,webPreferences:{backgroundThrottling:false,partition:"roomy-visual"}});
  let failed = false;
  try {
    await win.loadURL(url);
    await js(win, `localStorage.setItem('arcaAppearance','light')`);
    const firstLoad = new Promise(resolve => win.webContents.once('did-finish-load',resolve));
    win.reload(); await firstLoad;
    await ready(win,"Notes from the design meeting");
    await screenshot(win,"wide-light-idle");
    win.setSize(1440,820);
    for (const width of [200, 420]) {
      await js(win, `localStorage.setItem('arcaSidebarWidth','${width}')`);
      const resized = new Promise(resolve => win.webContents.once('did-finish-load',resolve));
      win.reload(); await resized;
      await ready(win,"Notes from the design meeting");
      await screenshot(win,`wide-light-sidebar-${width}-idle`);
    }
    await js(win, `localStorage.removeItem('arcaSidebarWidth')`);
    const reset = new Promise(resolve => win.webContents.once('did-finish-load',resolve));
    win.setSize(1240,820); win.reload(); await reset;
    await ready(win,"Notes from the design meeting");
    win.setSize(460,820);
    await screenshot(win,"narrow-light-idle");
    await js(win, `localStorage.setItem('arcaAppearance','dark')`);
    win.setSize(1240,820);
    const loaded = new Promise(resolve => win.webContents.once('did-finish-load',resolve));
    win.reload(); await loaded;
    await ready(win,"Notes from the design meeting");
    win.setSize(460,820);
    await screenshot(win,"narrow-dark-idle");
    win.setSize(1240,820);
    await ready(win,"Prepare the release");
    win.setSize(460,820);
    await screenshot(win,"narrow-dark-running-empty");
    await js(win, `(() => { const field=document.querySelector('.composer textarea:not([hidden])'); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(field,'Follow up with synthetic context\\nA second line'); field.dispatchEvent(new Event('input',{bubbles:true})); })()`);
    await screenshot(win,"narrow-dark-running-draft");
    win.setSize(1240,820);
    await screenshot(win,"wide-dark-running-draft");
  } catch(e) { console.error(e); failed = true; }
  finally { win.close(); app.exit(failed ? 1 : 0); }
}).catch(e=>{ console.error(e); app.exit(1); });
