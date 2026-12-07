import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from "react";
import type { LocalMeetingAudio, LocalMeetings } from "../data/localMeetings";
import { transcriptTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import "../styles/recording-audio.css";

type AudioReader = LocalMeetings["getAudio"];
type Channel = keyof LocalMeetingAudio["channelRangesSeconds"];

export function recordingChannel(channel: string | null): Channel | null {
  if (channel === "mic" || channel === "microphone" || channel === "me") return "mic";
  if (channel === "system" || channel === "systemAudio" || channel === "other") return "system";
  if (channel === "import" || channel === "mixed") return "import";
  return null;
}

export function useRecordingPlayback(id: string, read: AudioReader) {
  const [request, setRequest] = useState<{ id: string; read: AudioReader; audio: LocalMeetingAudio | null; failed?: boolean }>();
  const [decoded, setDecoded] = useState<{ audio: LocalMeetingAudio; duration: number }>();
  const [failedAudio, setFailedAudio] = useState<LocalMeetingAudio>();
  const element = useRef<HTMLAudioElement | null>(null);
  useEffect(() => {
    if (!read) return;
    const controller = new AbortController();
    void read(id, controller.signal).then((audio) => {
      if (!controller.signal.aborted) setRequest({ id, read, audio });
    }, () => {
      if (!controller.signal.aborted) setRequest({ id, read, audio: null, failed: true });
    });
    return () => controller.abort();
  }, [id, read]);

  const result = request?.id === id && request.read === read ? request : undefined;
  const source = result?.audio ?? null;
  const duration = source && decoded?.audio === source ? decoded.duration : 0;
  let status: "unsupported" | "loading" | "missing" | "error" | "ready" = "loading";
  if (!read) status = "unsupported";
  else if (result?.failed || (source && failedAudio === source)) status = "error";
  else if (result && !source) status = "missing";
  else if (duration > 0) status = "ready";

  const attach = useCallback((audio: HTMLAudioElement | null) => {
    if (!audio || !source) return;
    element.current = audio;
    audio.src = source.url;
    return () => {
      element.current = null;
      audio.pause();
      audio.removeAttribute("src");
      audio.load();
    };
  }, [source]);

  const fail = (audio: HTMLAudioElement) => {
    if (source && element.current === audio) setFailedAudio(source);
  };
  const loaded = (audio: HTMLAudioElement) => {
    if (!source || element.current !== audio) return;
    if (Number.isFinite(audio.duration) && audio.duration > 0) setDecoded({ audio: source, duration: audio.duration });
    else fail(audio);
  };
  const seek = (seconds: number) => {
    const audio = element.current;
    if (!audio || status !== "ready" || !Number.isFinite(seconds)) return;
    audio.currentTime = Math.max(0, Math.min(seconds, duration));
  };
  const canSeekSegment = (startMs: number, channel: string | null) => {
    const seconds = startMs / 1000;
    if (!source || status !== "ready" || !Number.isFinite(seconds) || seconds < 0 || seconds >= duration) return false;
    const ranges = source.channelRangesSeconds;
    const contains = (track: Channel) => ranges[track]?.some(({ start, end }) => start <= seconds && seconds < end) === true;
    if (channel === null) return contains("mic") || contains("system") || contains("import");
    const track = recordingChannel(channel);
    return track !== null && (contains(track) || contains("import"));
  };
  return { attach, element, loaded, fail, source, status, duration, seek, canSeekSegment };
}

type Playback = ReturnType<typeof useRecordingPlayback>;

const BAR_WIDTH = 3;
const BAR_GAP = 3.4;
const WAVE_HEIGHT = 22;

function Waveform({ peaks, progress }: { peaks: number[]; progress: number }) {
  const ref = useRef<SVGSVGElement>(null);
  const [width, setWidth] = useState(0);
  useEffect(() => {
    const svg = ref.current;
    if (!svg) return;
    const observer = new ResizeObserver(([entry]) => { if (entry) setWidth(entry.contentRect.width); });
    observer.observe(svg);
    return () => observer.disconnect();
  }, []);
  const count = Math.min(peaks.length, Math.max(1, Math.floor((width + BAR_GAP) / (BAR_WIDTH + BAR_GAP))));
  const inset = (width - (count * BAR_WIDTH + (count - 1) * BAR_GAP)) / 2;
  return <svg ref={ref} aria-hidden="true" className="recording-audio-wave" height={WAVE_HEIGHT}>
    {Array.from({ length: count }, (_, index) => {
      const start = Math.floor(index * peaks.length / count);
      const end = Math.floor((index + 1) * peaks.length / count);
      const height = 4 + 18 * Math.max(...peaks.slice(start, end));
      return <rect key={index} x={inset + index * (BAR_WIDTH + BAR_GAP)} y={(WAVE_HEIGHT - height) / 2} width={BAR_WIDTH}
        height={height} rx={1.5} data-played={index / count < progress} />;
    })}
  </svg>;
}

export function RecordingAudioBar({ playback }: { playback: Playback }) {
  const { t, lang } = useLanguage();
  const [seconds, setSeconds] = useState(0);
  const [playing, setPlaying] = useState(false);
  const { attach, element, status, duration, source } = playback;
  if (status === "unsupported") return null;
  if (status === "missing" || status === "error") return <div role="status" className="recording-audio-status">
    {t(status === "missing" ? "meetingAudioMissing" : "meetingAudioError")}
  </div>;

  const ready = status === "ready";
  const peaks = source?.peaks ?? [];
  const hasWaveform = peaks.length > 0;
  const progress = ready ? Math.min(1, seconds / duration) : 0;
  const time = `${transcriptTime(seconds, lang)} / ${transcriptTime(duration, lang)}`;
  const seek = (next: number) => {
    playback.seek(next);
    if (element.current) setSeconds(element.current.currentTime);
  };
  const step = (event: KeyboardEvent<HTMLInputElement>) => {
    const current = element.current?.currentTime ?? seconds;
    let next: number;
    switch (event.key) {
      case "ArrowUp": case "ArrowRight": next = current + duration * 0.05; break;
      case "ArrowDown": case "ArrowLeft": next = current - duration * 0.05; break;
      default: return;
    }
    event.preventDefault();
    seek(next);
  };
  return <>
    {source && <audio ref={attach} crossOrigin="anonymous" preload="metadata"
      onLoadedMetadata={(event) => { setSeconds(event.currentTarget.currentTime); playback.loaded(event.currentTarget); }}
      onTimeUpdate={(event) => setSeconds(event.currentTarget.currentTime)}
      onSeeking={(event) => setSeconds(event.currentTarget.currentTime)}
      onPlay={() => setPlaying(true)} onPause={() => setPlaying(false)}
      onEnded={(event) => { event.currentTarget.currentTime = 0; setSeconds(0); setPlaying(false); }}
      onError={(event) => playback.fail(event.currentTarget)} />}
    {ready ? <div className="recording-audio-bar swiftLib-glass" role="group" aria-label={t("meetingAudioPlayer")}>
      <button type="button" className="recording-audio-toggle" aria-label={t(playing ? "meetingAudioPause" : "meetingAudioPlay")}
        onClick={() => {
          const audio = element.current;
          if (!audio) return;
          if (!audio.paused) audio.pause();
          else {
            if (audio.ended || audio.currentTime >= duration) audio.currentTime = 0;
            void audio.play().catch((error: unknown) => {
              // Pausing or leaving while play is pending can abort that request.
              if (!(error instanceof DOMException && error.name === "AbortError")) playback.fail(audio);
            });
          }
        }}>
        <Icon name={playing ? "pause" : "play"} />
      </button>
      <div className="recording-audio-seek" data-waveform={hasWaveform}>
        {hasWaveform && <Waveform peaks={peaks} progress={progress} />}
        <input type="range" aria-label={t("meetingAudioPosition")} aria-valuetext={time} min={0} max={duration}
          step="any" value={seconds} onChange={(event) => seek(event.currentTarget.valueAsNumber)} onKeyDown={step} />
      </div>
      <span className="recording-audio-time">{time}</span>
    </div> : <div role="status" className="recording-audio-status">{t("meetingAudioLoading")}</div>}
  </>;
}
