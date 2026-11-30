import { act, renderHook, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { microphone } from "./microphone";
import type { TalkServices } from "./session";
import { useTalk } from "./useTalk";

vi.mock("./microphone", () => ({ microphone: vi.fn(async () => async () => {}) }));

async function open(voiceTurn: NonNullable<TalkServices["voiceTurn"]>, execute: Parameters<typeof useTalk>[2]) {
  const api = {
    prepare: vi.fn(async () => {}), openChat: vi.fn(async () => ({ id: "hidden" })),
    closeChat: vi.fn(async () => {}), voiceTurn,
    recognize: vi.fn(async () => ({ text: "이 파일을 고쳐 주세요", language: "ko" })),
    onSpeaking: () => () => {}, speak: vi.fn(async () => {}), stopVoice: vi.fn(async () => {}),
  };
  const hook = renderHook(() => useTalk(api, 1, execute, false));
  await act(() => hook.result.current.toggle());
  const receive = vi.mocked(microphone).mock.lastCall![1];
  function utterance() {
    act(() => {
      for (let i = 0; i < 32; i++) {
        const level = i < 12 ? 0.1 : 0;
        receive({ level, pcm: new Float32Array(640).fill(level) });
      }
    });
  }
  return { ...hook, api, utterance };
}

it("speaks acceptance after dispatch, keeps talking during project work, and summarizes the completed result", async () => {
  let callbacks!: Parameters<Parameters<typeof useTalk>[2]>[1];
  let finish!: (ok: boolean) => void;
  const execute = vi.fn<Parameters<typeof useTalk>[2]>((_text, events) => {
    callbacks = events;
    return new Promise(resolve => { finish = resolve; });
  });
  const voiceTurn = vi.fn<NonNullable<TalkServices["voiceTurn"]>>()
    .mockResolvedValueOnce("work")
    .mockImplementationOnce(async (_id, _text, delta) => { delta("네."); return "done"; })
    .mockImplementationOnce(async (_id, _text, delta) => { delta("파일을 고쳤어요."); return "done"; });
  const view = await open(voiceTurn, execute);
  view.utterance();
  await waitFor(() => expect(execute).toHaveBeenCalledWith("이 파일을 고쳐 주세요", expect.any(Object)));
  expect(view.api.speak).not.toHaveBeenCalled();
  act(() => callbacks.onDispatched());
  await waitFor(() => expect(view.api.speak).toHaveBeenCalledWith("프로젝트에서 시작했어요.", "ko"));
  view.utterance();
  await waitFor(() => expect(view.api.speak).toHaveBeenCalledWith("네.", "ko"));
  act(() => { callbacks.onCompleted("Updated file."); finish(true); });
  await waitFor(() => expect(view.api.speak).toHaveBeenCalledWith("파일을 고쳤어요.", "ko"));
  expect(voiceTurn.mock.lastCall).toEqual(["hidden", "Updated file.", expect.any(Function), "ko"]);
  view.unmount();
  expect(view.api.closeChat).toHaveBeenCalledWith("hidden");
});

it("discards a superseded handoff and reports a rejected dispatch without saying it started", async () => {
  let decide!: (result: "work") => void;
  const execute = vi.fn(async () => false);
  const voiceTurn = vi.fn<NonNullable<TalkServices["voiceTurn"]>>()
    .mockImplementationOnce(() => new Promise(resolve => { decide = resolve; }))
    .mockResolvedValueOnce("work");
  const view = await open(voiceTurn, execute);
  view.utterance();
  await waitFor(() => expect(voiceTurn).toHaveBeenCalledOnce());
  view.utterance();
  act(() => decide("work"));
  await waitFor(() => expect(view.api.speak).toHaveBeenCalledWith("프로젝트 요청을 마치지 못했어요. 채팅을 확인해 주세요.", "ko"));
  expect(execute).toHaveBeenCalledOnce();
  expect(view.api.speak).toHaveBeenCalledTimes(1);
  view.unmount();
});
