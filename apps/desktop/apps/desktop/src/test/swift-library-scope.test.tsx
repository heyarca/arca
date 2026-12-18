import {act,fireEvent,render,screen} from "@testing-library/react";import {it,expect} from "vitest";const click=(e:HTMLElement)=>fireEvent.click(e);
import {Library} from "../screens/Library";
import type {useRelay} from "../data/useRelay";
import {fixtureData,meeting,relayConnection} from "./fixtures";
import {vi} from "vitest";
it("does not re-read the previous repository's selected recording UID using the replacement scope",async()=>{
 let generation=3;
 const readMeeting=vi.fn(async()=>({generation,value:{kind:"ready" as const,meeting}}));
 const data=fixtureData({listMeetings:async()=>({generation,value:{kind:"ready",meetings:[meeting.summary]}}),readMeeting});
 function showLib(repo:string){const relay={state:{status:"attached",connection:{...relayConnection,repository:{fullName:repo}}},generation,busy:false,stale:false,configured:true,issue:null,accept:(g:number)=>g===generation,readFailure:()=>false} as unknown as ReturnType<typeof useRelay>;return <Library data={data} relay={relay} openProfile={()=>{}}/>;}
 const view=render(showLib("synthetic/one"));click(await screen.findByRole("button",{name:/Synthetic planning session/}));await screen.findByRole("heading",{name:/Synthetic planning session/});readMeeting.mockClear();generation=4;view.rerender(showLib("synthetic/two"));await act(async()=>{});expect(readMeeting.mock.calls).toEqual([]);
});
