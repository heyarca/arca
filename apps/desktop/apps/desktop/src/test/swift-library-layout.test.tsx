import {fireEvent,render,screen,within} from "@testing-library/react";
import {expect,it} from "vitest";
import {UiFixture} from "../../e2e/ui-fixture";
it("keeps the connected library list and detail in the horizontal split", async()=>{render(<UiFixture/>);await screen.findByRole("button",{name:"Prepare the release"});fireEvent.click(within(screen.getByRole("navigation")).getByRole("button",{name:"Notetaker"}));await screen.findByRole("button",{name:/Product planning/});expect(document.querySelector(".swiftLib > .swiftLib-list + .swiftLib-detail")).not.toBeNull();});