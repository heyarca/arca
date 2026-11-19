import asyncio
import subprocess
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from httpx import ASGITransport, AsyncClient

import engine
import server

TOKEN = "synthetic-service-credential"
AUTH = {"authorization": f"Bearer {TOKEN}"}


class TranscribeTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.enterContext(patch.object(server, "TOKEN", TOKEN))
        self.enterContext(patch.object(server, "MAX_BYTES", 64))
        self.enterContext(patch.object(server, "MULTIPART_OVERHEAD_BYTES", 512))
        self.enterContext(patch.object(server, "sem", asyncio.Semaphore(1)))
        self.enterContext(patch.dict(server.state))
        self.decoder = self.enterContext(patch.object(engine, "transcribe", side_effect=self.decode))
        self.client = await self.enterAsyncContext(AsyncClient(
            transport=ASGITransport(app=server.app), base_url="http://studio.invalid",
        ))

    def decode(self, path, model, language, prompt, use_vad):
        self.assertEqual(Path(path).read_bytes(), b"synthetic bytes")
        self.assertEqual((model, language, prompt, use_vad), (server.MODEL, None, "test prompt", True))
        self.temporary = Path(path)
        return SimpleNamespace(text="테스트", duration=1.0, segments=[], language="ko", elapsed=0.1)

    async def test_auth_size_and_admission_precede_body_reads(self):
        consumed = False

        async def body():
            nonlocal consumed
            consumed = True
            yield b"synthetic bytes"

        headers = {"content-type": "multipart/form-data; boundary=b"}
        self.assertEqual((await self.client.post("/v1/transcribe", headers=headers, content=body())).status_code, 401)
        too_large = {**AUTH, **headers, "content-length": str(server.MAX_BYTES + server.MULTIPART_OVERHEAD_BYTES + 1)}
        self.assertEqual((await self.client.post("/v1/transcribe", headers=too_large, content=body())).status_code, 413)
        with patch.dict(server.state, queued=server.MAX_QUEUE):
            result = await self.client.post("/v1/transcribe", headers={**AUTH, **headers}, content=body())
            self.assertEqual(result.status_code, 503)
        self.assertFalse(consumed)
        self.decoder.assert_not_called()

    async def test_stream_and_file_limits(self):
        async def chunked():
            yield b'--b\r\nContent-Disposition: form-data; name="file"; filename="test.m4a"\r\n\r\n'
            yield bytes(server.MAX_BYTES + server.MULTIPART_OVERHEAD_BYTES)
            yield b"\r\n--b--\r\n"

        result = await self.client.post("/v1/transcribe", headers={**AUTH, "content-type": "multipart/form-data; boundary=b"},
                                        content=chunked())
        self.assertEqual(result.status_code, 413)
        result = await self.client.post("/v1/transcribe", headers=AUTH, files={"file": ("test.m4a", bytes(65))})
        self.assertEqual(result.status_code, 413)
        self.assertEqual(server.state["queued"], 0)
        self.decoder.assert_not_called()

    async def test_upload_deadline_releases_admission(self):
        async def unfinished_body():
            yield b"--b\r\n"
            await asyncio.Event().wait()

        with patch.object(server, "MAX_WAIT", 0.01):
            result = await self.client.post("/v1/transcribe", headers={**AUTH, "content-type": "multipart/form-data; boundary=b"},
                                            content=unfinished_body())
        self.assertEqual(result.status_code, 503)
        self.assertEqual((server.state["busy"], server.state["queued"]), (0, 0))
        self.decoder.assert_not_called()

    async def test_normal_multipart_passes_to_decoder_and_removes_temp_file(self):
        response = await self.client.post("/v1/transcribe", headers=AUTH,
                                          files={"file": ("test.m4a", b"synthetic bytes")},
                                          data={"language": "auto", "prompt": "test prompt"})
        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual(response.json()["text"], "테스트")
        self.assertFalse(self.temporary.exists())
        self.assertEqual((server.state["busy"], server.state["queued"]), (0, 0))

    async def test_invalid_form_does_not_decode(self):
        response = await self.client.post("/v1/transcribe", headers={**AUTH, "content-type": "multipart/form-data; boundary=b"},
                                          content=b"not a multipart fixture")
        self.assertEqual(response.status_code, 400)
        self.decoder.assert_not_called()


class DecoderTests(unittest.TestCase):
    def test_decoded_pcm_limit_and_timeout(self):
        with tempfile.NamedTemporaryFile() as audio, patch.object(engine, "MAX_PCM_BYTES", 4), patch.object(
            engine.subprocess, "run", return_value=SimpleNamespace(stdout=b"\x00\x80\x00\x40"),
        ) as process:
            self.assertEqual(engine.load_audio(audio.name).tolist(), [-1.0, 0.5])
            args, kwargs = process.call_args
            self.assertEqual(args[0][args[0].index("-fs") + 1], "5")
            self.assertEqual(args[0][args[0].index("-i") + 1], "fd:")
            self.assertEqual(kwargs["timeout"], engine.FFMPEG_TIMEOUT_SECONDS)
            process.return_value = SimpleNamespace(stdout=bytes(6))
            with self.assertRaises(ValueError):
                engine.load_audio(audio.name)

    def test_unprovisioned_model_never_resolves_to_a_remote_repo(self):
        with tempfile.TemporaryDirectory() as home, patch.object(engine, "HERE", home):
            with self.assertRaisesRegex(ValueError, "not provisioned"):
                engine.model_path("turbo")
            directory = Path(home, "models", "whisper-large-v3-turbo")
            directory.mkdir(parents=True)
            (directory / "config.json").touch()
            (directory / "weights.safetensors").touch()
            self.assertEqual(Path(engine.model_path("turbo")), directory.resolve())


class OperationalTests(unittest.TestCase):
    def test_launcher_requires_a_token_before_starting_uvicorn(self):
        # The only executable the shell can reach in this fixture exits without starting anything.
        with tempfile.TemporaryDirectory() as home:
            directory = Path(home)
            script = directory / "run.sh"
            script.write_bytes(Path("run.sh").read_bytes())
            stub = directory / ".venv/bin/uvicorn"
            stub.parent.mkdir(parents=True)
            stub.write_text('#!/bin/bash\n[[ "$ARCA_STT_TOKEN" == synthetic && "$HF_HUB_OFFLINE" == 1 ]] || exit 2\n')
            stub.chmod(0o700)
            cmd = ["/bin/bash", str(script)]
            self.assertNotEqual(subprocess.run(cmd, env={}, capture_output=True).returncode, 0)
            token = directory / ".token"
            token.touch()
            self.assertNotEqual(subprocess.run(cmd, env={}, capture_output=True).returncode, 0)
            token.write_text("synthetic\n")
            self.assertEqual(subprocess.run(cmd, env={}, capture_output=True).returncode, 0)
