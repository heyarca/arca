import type { HarnessData, RunSummary } from "../data/harness";
import type { LocalMeeting } from "../data/localMeetings";
import { fixtureData, identity, snapshot } from "./fixtures";

export function meetingHandoffFixture() {
  const meeting: LocalMeeting = {
    id: "sample-meeting", createdAt: Date.UTC(2026, 11, 7, 1), phase: "complete", provider: null, model: null,
    durationMs: 720000, transcriptionMs: 1000, notesMs: 1000, error: null,
    segments: [{ startMs: 12000, endMs: 18000, text: "금요일까지 요금제를 비교해 볼게요.", channel: "mic" }],
    notes: {
      title: "디자인팀 도구 선정", tldr: "다음 분기에 쓸 도구를 고르기로 했습니다. 금요일까지 후보 두 곳의 요금과 지원 범위를 비교합니다.",
      decisions: [], topics: [], promises: [
        { who: "서진", what: "후보 두 곳의 팀 요금제 비교표 작성", due: "2026-12-11", segment: 0, beneficiary: null, receipt: "receipt-1" },
        { who: "지우", what: "팀원들의 의견 정리", due: null, segment: 0, beneficiary: null },
        { who: "서진", what: "업체 현장 방문 및 검토", due: null, segment: 0, beneficiary: null },
        { who: "미정", what: "기술 지원 범위 조사", due: null, segment: 0, beneficiary: null },
      ],
    },
  };
  const data = fixtureData({
    signInState: async () => snapshot({ status: "linked", identity: { ...identity, name: "서진" } }),
    localMeetings: {
      list: async () => ({ meetings: [{ ...meeting, title: meeting.notes!.title, tldr: meeting.notes!.tldr }], promises: [] }),
      detail: async () => ({ meeting, downloaded: 0, total: 0 }),
      import: async () => "", retry: async () => "", automatic: async () => true, setAutomatic: async value => value,
    },
  });
  const runs = new Map<string, RunSummary>();
  const harness: HarnessData = {
    listRuns: async () => Array.from(runs.values(), run => ({ run, title: null })),
    createRun: async (projectId, _text, key) => {
      const run = runs.get(key) ?? { projectId, runId: "run-" + runs.size, state: "queued", threadId: null,
        lastEventSequence: 0, createdAt: new Date(0).toISOString(), updatedAt: new Date(0).toISOString() };
      runs.set(key, run);
      return run;
    },
    getRun: async id => {
      const run = Array.from(runs.values()).find(item => item.runId === id);
      if (!run) throw new Error("Missing fixture run");
      return run;
    },
    subscribe: async () => () => {},
    postMessage: async () => { throw new Error("unused"); },
    stopRun: async () => { throw new Error("unused"); },
    respondApproval: async () => { throw new Error("unused"); },
  };
  return { data, harness, runs, notes: meeting.notes! };
}
