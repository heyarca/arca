import {fireEvent,render,screen,within} from "@testing-library/react";
import {expect,it} from "vitest";
import {UiFixture} from "../../e2e/ui-fixture";
import {catalogs} from "../strings/catalog";
const en=catalogs.en;
const click=(e:HTMLElement)=>fireEvent.click(e);
const nav=async(name:string)=>{if(name===en.library){click(within(screen.getByRole("navigation")).getByRole("button",{name:en.memory}));click(within(await screen.findByRole("region",{name:en.memoryRecentRecordings})).getByRole("button",{name:en.memorySeeAll}));return;}click(within(screen.getByRole("navigation")).getByRole("button",{name}));};
const key=(key:string,shiftKey=false)=>fireEvent.keyDown(window,{key,metaKey:true,shiftKey});
// Actions moved into the quest panel beside the chat; "All tasks" opens the full list.
const actions=async()=>click(await screen.findByRole("button",{name:en.questAll}));
async function show(){render(<UiFixture/>);await screen.findByRole("button",{name:"Prepare the release"});}
it("same Settings shortcut still opens after Esc",async()=>{await show(); key(",");expect(await screen.findByRole("dialog",{name:en.account})).not.toBeNull();fireEvent.keyDown(window,{key:"Escape"});expect(screen.queryByRole("dialog")).toBeNull();key(",");expect(await screen.findByRole("tablist",{name:en["settingsUi.sections"]})).not.toBeNull();});
it("People you met opens Memory on People",async()=>{await show(); click(screen.getByRole("button",{name:en.account})); click(screen.getByText(en["profileUi.seeEveryone"]).closest("button")!);expect(await screen.findByRole("tab",{name:en.memoryPeople,selected:true})).not.toBeNull();expect(screen.queryByRole("dialog")).toBeNull();});
it("Done selection is cleared on explicit switch to Needs you",async()=>{await show();await actions();const done=await screen.findByRole("button",{name:en["actionsUi.done"]});await screen.findByText("Update the recording controls",{selector:".swift-caption-label"});click(done);click(await screen.findByRole("button",{name:/Review the meeting notes/}));click(screen.getByRole("button",{name:en["actionsUi.needsYou"]}));expect(screen.getByRole("button",{name:/Update the recording controls/}).getAttribute("aria-current")).toBe("true");});
it("starting a live capture from a selected meeting retires that detail",async()=>{await show();await nav(en.library);click(await screen.findByRole("button",{name:/Product planning/}));await screen.findByRole("heading",{name:/Launch priorities/});key("n",true);await screen.findByRole("button",{name:en.recordStop});expect(screen.queryByRole("heading",{name:/Launch priorities/})).toBeNull();});
it("validating an empty project does not discard the handed off text",async()=>{await show();await actions();const f=await screen.findByRole("textbox",{name:en["actionsUi.handoff"]});fireEvent.input(f,{target:{value:"Keep this draft"}});click(screen.getByRole("button",{name:en["actionsUi.handoffSend"]}));const body=screen.getByRole("textbox",{name:en.talkToArca}) as HTMLTextAreaElement;click(screen.getByRole("button",{name:en.send}));await screen.findByText(en.projectRequired);expect(body.value).toBe("Keep this draft");});
