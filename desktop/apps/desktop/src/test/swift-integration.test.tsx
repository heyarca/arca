import {fireEvent,render,screen,within} from "@testing-library/react";
import {expect,it} from "vitest";
import {UiFixture} from "../../e2e/ui-fixture";
import {catalogs} from "../strings/catalog";
const en=catalogs.en;
const click=(e:HTMLElement)=>fireEvent.click(e);
const nav=(name:string)=>click(within(screen.getByRole("navigation")).getByRole("button",{name}));
const key=(key:string)=>fireEvent.keyDown(window,{key,metaKey:true});
async function show(){render(<UiFixture/>);await screen.findByText("Prepare the release");}
it("same Settings shortcut still opens after header Back",async()=>{await show(); key(",");click(await screen.findByRole("button",{name:en.back}));key(",");expect(screen.queryByRole("button",{name:en.back})).not.toBeNull();});
it("Profile opens existing Memory graph",async()=>{await show(); nav(en.profile); const e=screen.getByRole("button",{name:/Open the graph/i});click(e);expect(screen.queryByText(en["localUi.memoryConnectDots"])).not.toBeNull();});
it("Done selection is cleared on explicit switch to Needs you",async()=>{await show();nav(en.actions);const done=await screen.findByRole("button",{name:en["actionsUi.done"]});await screen.findByText("Update the recording controls",{selector:".swift-caption-label"});click(done);click(await screen.findByRole("button",{name:/Review the meeting notes/}));click(screen.getByRole("button",{name:en["actionsUi.needsYou"]}));expect(screen.getByRole("button",{name:/Update the recording controls/}).getAttribute("aria-current")).toBe("true");});
it("starting a live capture from a selected meeting retires that detail",async()=>{await show();nav(en.library);click(await screen.findByRole("button",{name:/Product planning/}));await screen.findByRole("heading",{name:/Launch priorities/});key("n");await screen.findByRole("button",{name:en.recordStop});expect(screen.queryByRole("heading",{name:/Launch priorities/})).toBeNull();});
it("validating an empty project does not discard the handed off text",async()=>{await show();nav(en.actions);const f=await screen.findByRole("textbox",{name:en["actionsUi.handoff"]});fireEvent.input(f,{target:{value:"Keep this draft"}});click(screen.getByRole("button",{name:en["actionsUi.handoffSend"]}));const body=screen.getByRole("textbox",{name:en.talkToArca}) as HTMLTextAreaElement;click(screen.getByRole("button",{name:en.send}));await screen.findByText(en.projectRequired);expect(body.value).toBe("Keep this draft");});
