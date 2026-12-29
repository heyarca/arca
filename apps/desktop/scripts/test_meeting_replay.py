"""Contract for the public/synthetic, local-only replay command."""
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, call, patch

import meeting_replay as replay


class Tests(unittest.TestCase):
    def test_only_the_daemon_listening_line_selects_a_loopback_port(self):
        self.assertEqual(replay.port(b"listening 15731\n"), 15731)
        for value in [b"", b"listening 0\n", b"listening 65536\n",
                      b"listen 8000\n", b"listening http://example.invalid\n"]:
            with self.assertRaises(ValueError):
                replay.port(value)

    def test_open_pipe_without_a_complete_port_line_is_bounded(self):
        r, w = os.pipe()
        with os.fdopen(w, "wb", buffering=0) as writer, os.fdopen(r, "rb") as reader:
            writer.write(b"listening 1")
            with self.assertRaises(TimeoutError):
                replay.daemon_port(reader, timeout=0.05)

    def test_pending_analysis_finishes_before_scoring_but_silence_still_counts(self):
        mid = "f93e5363-08e8-492e-91fb-870e7f801505"
        meeting = dict(id=mid, phase="transcriptReady", transcription="local",
                       segments=[dict(text="hello")], notes=None, error=None)
        pending = dict(meeting=meeting, speakers=dict(turns=[{}], resplit="processing"))
        silent = dict(meeting=meeting, speakers=dict(turns=[{}], resplit="ready", analysis="noVoices"))
        unavailable = dict(meeting=meeting, speakers=dict(turns=[{}], resplit="ready"))
        with TemporaryDirectory() as tmp, patch("time.sleep"):
            wav = Path(tmp) / "sample.wav"
            wav.write_bytes(b"fixture")
            request = Mock(side_effect=[mid, pending, silent])
            self.assertEqual(replay.transcribe(request, wav, 1), silent)
            path, body, mime = request.call_args_list[0].args
            self.assertTrue(path.startswith("import?") and "transcription=local" in path.split("&"))
            self.assertEqual((body, mime), (b"fixture", "audio/wav"))
            self.assertEqual(request.call_args_list[1:], [call(mid), call(mid)])
            with self.assertRaises(ValueError):
                replay.validate(unavailable, mid)

    def test_environment_cannot_pass_account_or_network_configuration(self):
        with patch.dict(os.environ, {"HTTPS_PROXY": "test", "ARCA_HARNESSD_CONFIG": "test",
                                     "CLOUD_API_KEY": "test", "PATH": "/inherited", "LANG": "test"}):
            env = replay.environment(Path("/isolated"))
        self.assertEqual(env, dict(PATH="/usr/bin:/bin:/usr/sbin:/sbin", HOME="/isolated",
                                   TMPDIR="/isolated", LANG="en_US.UTF-8"))

    def test_results_do_not_overwrite_files_or_follow_existing_links(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / "test.result.json"
            replay.write_result(path, {"a": "발언"})
            self.assertEqual(json.loads(path.read_text()), {"a": "발언"})
            self.assertEqual(path.stat().st_mode & 0o077, 0)
            link = root / "alias"
            link.symlink_to(path)
            for dest in [link, path]:
                with self.assertRaises(FileExistsError):
                    replay.write_result(dest, {"a": "changed"})
            self.assertEqual(json.loads(path.read_text()), {"a": "발언"})

    def test_output_names_match_both_scoring_modes_and_reject_collisions(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            wav = root / "ES2002a.Mix-Headset.wav"
            wav.touch()
            self.assertEqual(replay.paths(wav, root), (
                root / "ES2002a.Mix-Headset.result.json", root / "ES2002a.old.spans"))
            other = root / "ES2002a.wav"
            other.touch()
            with self.assertRaises(ValueError):
                replay.plan([wav, other], root)
            with self.assertRaises(ValueError):
                replay.plan([wav, wav], root)
            (root / "ES2002a.old.spans").touch()
            with self.assertRaises(FileExistsError):
                replay.plan([wav], root)

    def test_disallow_provider_results_and_failed_or_incomplete_imports(self):
        meeting = dict(id="unique-id", phase="transcriptReady", transcription="local",
                       segments=[dict(startMs=1, endMs=50, text="hello", speakerNumber=1)],
                       notes=None, error=None)
        result = dict(meeting=meeting, speakers=dict(turns=[{}], resplit="ready"))
        replay.validate(result, "unique-id")
        for delta in [dict(id="another"), dict(phase="failed"), dict(transcription="mixed"),
                      dict(notes={}), dict(error="error"), dict(segments=[])]:
            with self.assertRaises(ValueError):
                replay.validate({**result, "meeting": {**meeting, **delta}}, "unique-id")
        for invalid in [{}, dict(resplit="noEngine", turns=[{}]), dict(resplit="ready", turns=[])]:
            with self.assertRaises(ValueError):
                replay.validate({**result, "speakers": invalid}, "unique-id")

    def test_pair_replay_packs_little_endian_pcm_under_a_fresh_private_profile(self):
        import wave
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            state = root / "state"
            state.mkdir()
            mic, system = [root / f"demo-{k}.wav" for k in ("mic", "system")]
            with self.assertRaises(ValueError):
                replay.plan_pairs([mic], root)
            for path, length in ((mic, 16), (system, 12)):
                with wave.open(str(path), "wb") as audio:
                    audio.setparams((1, 2, 16000, length, "NONE", ""))
                    audio.writeframes(bytes(range(length * 2)))
            result = root / "demo.result.json"
            self.assertEqual(replay.plan_pairs([mic], root), [(mic, system, result)])
            mid = replay.stage_pair(state, mic, system)
            session = state / "recordings/owners/desktop/sessions" / mid
            self.assertEqual((session / "microphone.caf").read_bytes()[68:], bytes(range(32)))
            self.assertEqual((session / "systemAudio.caf").read_bytes()[68:], bytes(range(24)))
            self.assertEqual(session.stat().st_mode & 0o077, 0)
            self.assertEqual((session / "finished").read_bytes(), b"arca-audio-v1\n")
            with self.assertRaises(ValueError):
                replay.plan_pairs([mic, mic], root)
            with self.assertRaises(ValueError):
                replay.plan_pairs([system], root)
            result.touch()
            with self.assertRaises(FileExistsError):
                replay.plan_pairs([mic], root)

    def test_pair_replay_rejects_stereo_and_truncated_wav(self):
        import wave
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            wav = root / "invalid.wav"
            with wave.open(str(wav), "wb") as audio:
                audio.setparams((2, 2, 16000, 2, "NONE", ""))
                audio.writeframes(bytes(range(8)))
            with self.assertRaises(ValueError):
                replay.caf_bytes(wav)
            with wave.open(str(wav), "wb") as audio:
                audio.setparams((1, 2, 16000, 4, "NONE", ""))
                audio.writeframes(bytes(range(8)))
            wav.write_bytes(wav.read_bytes()[:-1])
            with self.assertRaises(ValueError):
                replay.caf_bytes(wav)

    def test_bad_model_is_rejected_before_starting_any_process(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ["daemon", "baseline", "bundle/whisper/whisper-cli",
                         "bundle/speaker-diarizer/arca-speaker-diarizer"]:
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).touch(mode=0o700)
            for name in ["bad.bin", "demo-mic.wav", "demo-system.wav"]:
                (root / name).write_bytes(b"invalid")
            for mode in [["--paired"], ["--baseline", str(root / "baseline")]]:
                args = ["meeting_replay.py", "--daemon", str(root / "daemon"), "--bundle", str(root / "bundle"),
                        "--model", str(root / "bad.bin"), *mode, "--out", str(root / "out"),
                        str(root / "demo-mic.wav")]
                with patch("sys.argv", args), patch("subprocess.Popen") as opened, patch("subprocess.run") as run:
                    with self.assertRaisesRegex(ValueError, "pinned Whisper"):
                        replay.main()
                opened.assert_not_called()
                run.assert_not_called()
                self.assertFalse((root / "out").exists())

    def test_silence_is_distinguishable_from_a_broken_helper(self):
        self.assertEqual(replay.spans(b"[]"), [])
        self.assertEqual(replay.spans(b'[{"voice":"1","startMs":4,"endMs":21}]')[0]["voice"], "1")
        for value in [b"null", b"{}", b"[1]", b'[{"voice":"","startMs":0,"endMs":3}]',
                      b'[{"voice":"1","startMs":9,"endMs":1}]']:
            with self.assertRaises(ValueError):
                replay.spans(value)


if __name__ == "__main__":
    unittest.main()
