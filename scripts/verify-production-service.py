#!/usr/bin/env python3
"""Exercise a previously signature-verified production package with temporary data."""
import argparse
import hashlib
import http.server
import json
import os
import pathlib
import select
import signal
import socket
import ssl
import subprocess
import tempfile
import threading
import time
import uuid
import zipfile


class Provider(http.server.BaseHTTPRequestHandler):
    mode = 'ok'
    requests = []

    def log_message(self, *args):
        pass

    def do_GET(self):
        body = {'models': [{'name': 'fixture-model'}]} if self.path.endswith('/api/tags') else {'data': [{'id': 'fixture-model'}]}
        self.reply(200, json.dumps(body).encode())

    def reply(self, status, body):
        self.send_response(status)
        self.send_header('Content-Length', str(len(body)))
        self.send_header('Connection', 'close')
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        self.requests.append((self.path, body))
        assert body['model'] == 'fixture-model' and body['stream'] is True
        assert body['messages']
        mode = self.mode
        if mode == 'error':
            self.reply(429, b'controlled provider rejection')
            return
        if self.path.startswith('/anthropic/'):
            assert self.headers['x-api-key'] == 'fixture-only'
            assert self.headers['anthropic-version'] == '2023-06-01'
            first = 'event: message_start\ndata: {"message":{"usage":{"input_tokens":7}}}\n\nevent: content_block_delta\ndata: {"delta":{"type":"text_delta","text":"后台"}}\n\n'
            last = 'event: content_block_delta\ndata: {"delta":{"type":"text_delta","text":"继续"}}\n\nevent: message_delta\ndata: {"usage":{"output_tokens":2}}\n\nevent: message_stop\ndata: {}\n\n'
        elif self.path.startswith('/ollama/'):
            first = '{"message":{"content":"后台"},"done":false}\n'
            last = '{"message":{"content":"继续"},"done":false}\n{"done":true,"prompt_eval_count":7,"eval_count":2}\n'
        else:
            assert self.headers['Authorization'] == 'Bearer fixture-only'
            first = 'data: {"choices":[{"delta":{"content":"后台"}}]}\n\n'
            last = 'data: {"choices":[{"delta":{"content":"继续"}}]}\n\ndata: {"usage":{"prompt_tokens":7,"completion_tokens":2}}\n\ndata: [DONE]\n\n'
        first, last = first.encode(), last.encode()
        self.send_response(200)
        self.send_header('Content-Type', 'application/x-ndjson' if '/ollama/' in self.path else 'text/event-stream')
        self.send_header('Content-Length', str(len(first) + len(last)))
        self.send_header('Connection', 'close')
        self.end_headers()
        try:
            self.wfile.write(first)
            self.wfile.flush()
            if mode == 'hold':
                select.select([self.connection], [], [], 10)
                return
            time.sleep(0.5)
            split = last.index('继'.encode()) + 1
            self.wfile.write(last[:split])
            self.wfile.flush()
            time.sleep(0.04)
            self.wfile.write(last[split:])
        except (BrokenPipeError, ConnectionResetError, ssl.SSLError):
            pass


class Client:
    def __init__(self, data):
        endpoint = json.loads((data / 'service.endpoint.json').read_text())
        self.sock = socket.create_connection(('127.0.0.1', endpoint['port']), timeout=10)
        self.file = self.sock.makefile('rwb')
        self.events = []
        self.write({'kind': 'request', 'protocolVersion': 1, 'appId': 'com.attson.ai', 'clientId': 'production-fixture', 'requestId': 'handshake', 'hostApi': '2.x', 'dataApi': '1.x', 'serviceApi': '1.x', 'dataDirectory': str(data), 'token': endpoint['token']})
        assert self.read()['kind'] == 'handshake'

    def write(self, frame):
        self.file.write(json.dumps(frame).encode() + b'\n')
        self.file.flush()

    def read(self):
        line = self.file.readline()
        assert line, 'service disconnected unexpectedly'
        return json.loads(line)

    def request(self, method, params):
        request_id = str(uuid.uuid4())
        self.write({'kind': 'request', 'requestId': request_id, 'method': method, 'params': params})
        while True:
            frame = self.read()
            if frame['kind'] == 'event':
                self.events.append(frame['event'])
                continue
            assert frame['requestId'] == request_id
            assert frame['kind'] == 'response', frame
            return frame['result']

    def message(self, session, message, status):
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            summary = self.request('ai.sessions.get', {'id': session})
            row = next(row for row in summary['messages'] if row['id'] == message)
            if row['status'] == status:
                return row
            assert row['status'] == 'streaming', row
            time.sleep(0.04)
        raise AssertionError(f'message did not reach {status}')

    def send(self, session):
        return self.request('ai.messages.send', {'sessionId': session, 'userContent': [{'type': 'text', 'text': 'controlled production fixture'}]})

    def close(self):
        self.file.close()
        self.sock.close()


def run(package, expected_hash):
    assert hashlib.sha256(package.read_bytes()).hexdigest() == expected_hash
    with tempfile.TemporaryDirectory(prefix='atai-production-') as temporary:
        root = pathlib.Path(temporary)
        unpacked = root / 'package'
        with zipfile.ZipFile(package) as archive:
            assert all(not pathlib.PurePosixPath(name).is_absolute() and '..' not in pathlib.PurePosixPath(name).parts for name in archive.namelist())
            archive.extractall(unpacked)
        manifest = json.loads((unpacked / 'manifest.json').read_text())
        assert manifest['appId'] == 'com.attson.ai'
        assert manifest['nativeService']['lifecycle'] == 'background'
        for name, expected in manifest['files'].items():
            assert hashlib.sha256((unpacked / name).read_bytes()).hexdigest() == expected, name
        executable = unpacked / manifest['nativeService']['entry']
        executable.chmod(0o700)
        cert, key = root / 'certificate.pem', root / 'fixture-key.pem'
        ca, ca_key = root / 'root-ca.pem', root / 'root-ca-key.pem'
        csr = root / 'server.csr'
        extensions = root / 'server-extensions.cnf'
        extensions.write_text('subjectAltName=IP:127.0.0.1,DNS:localhost\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n')
        commands = [
            ['openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1', '-subj', '/CN=AT AI Temporary Fixture CA', '-addext', 'basicConstraints=critical,CA:TRUE', '-addext', 'keyUsage=critical,keyCertSign,cRLSign', '-keyout', str(ca_key), '-out', str(ca)],
            ['openssl', 'req', '-new', '-newkey', 'rsa:2048', '-nodes', '-subj', '/CN=localhost', '-keyout', str(key), '-out', str(csr)],
            ['openssl', 'x509', '-req', '-in', str(csr), '-CA', str(ca), '-CAkey', str(ca_key), '-CAcreateserial', '-days', '1', '-extfile', str(extensions), '-out', str(cert)],
        ]
        for command in commands:
            subprocess.run(command, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        provider = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Provider)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert, key)
        provider.socket = context.wrap_socket(provider.socket, server_side=True)
        threading.Thread(target=provider.serve_forever, daemon=True).start()
        data = root / 'native-services' / 'com.attson.ai'
        data.mkdir(parents=True)
        legacy = root / 'ai'
        legacy.mkdir()
        (legacy / 'untouched').write_text('controlled legacy sentinel')
        env = dict(os.environ, SSL_CERT_FILE=str(ca), SSL_CERT_DIR=str(root / 'empty-certificates'))
        process = None
        client = None

        def start():
            child = subprocess.Popen([str(executable), '--endpoint', str(data / 'service.endpoint.json'), '--data-directory', str(data)], env=env)
            deadline = time.monotonic() + 10
            while time.monotonic() < deadline:
                assert child.poll() is None, 'service failed to start'
                if (data / 'service.endpoint.json').exists():
                    return child, Client(data)
                time.sleep(0.04)
            raise AssertionError('service did not start')

        try:
            process, client = start()
            for kind in ['openai', 'anthropic', 'ollama']:
                Provider.mode = 'ok'
                provider_id = kind
                client.request('ai.providers.upsert', {'provider': {'id': kind, 'name': kind, 'kind': kind, 'baseUrl': f'https://127.0.0.1:{provider.server_port}/{kind}/v1', 'apiKey': 'fixture-only', 'extraJson': '{}', 'sortOrder': 0, 'createdAt': 1, 'updatedAt': 1}})
                assert client.request('ai.providers.models.fetch', {'providerId': provider_id})
                client.request('ai.models.upsert', {'model': {'id': kind, 'providerId': provider_id, 'modelId': 'fixture-model', 'displayName': kind, 'capabilities': '["text"]', 'temperature': 0.2, 'maxTokens': 16, 'sortOrder': 0, 'createdAt': 1, 'updatedAt': 1}})
                session = client.request('ai.sessions.create', {'title': kind, 'modelId': kind})['id']
                sent = client.send(session)
                # Receive a real streamed delta, then remove the only UI connection.
                deadline = time.monotonic() + 10
                while not any(event['type'] == 'ai.message.delta' and event['messageId'] == sent for event in client.events):
                    assert time.monotonic() < deadline
                    frame = client.read()
                    assert frame['kind'] == 'event', frame
                    client.events.append(frame['event'])
                client.close()
                client = None
                time.sleep(0.8)
                client = Client(data)
                row = client.message(session, sent, 'done')
                assert json.loads(row['contentJson'])[0]['text'] == '后台继续'
                assert (row['promptTokens'], row['completionTokens']) == (7, 2)
                Provider.mode = 'hold'
                cancelled = client.send(session)
                assert client.request('ai.messages.cancel', {'assistantMessageId': cancelled}) is True
                client.message(session, cancelled, 'cancelled')
                Provider.mode = 'error'
                failed = client.send(session)
                assert client.message(session, failed, 'error')['errorMessage'] == 'AI_PROVIDER_HTTP'
                Provider.mode = 'ok'
                retried = client.request('ai.messages.retry', {'assistantMessageId': failed})
                client.message(session, retried, 'done')
                Provider.mode = 'hold'
                interrupted = client.send(session)
                client.close()
                client = None
                process.send_signal(signal.SIGINT)
                assert process.wait(timeout=10) == 0
                process, client = start()
                client.message(session, interrupted, 'cancelled')
                print(f'{kind}: TLS, stream, split UTF-8, usage, disconnect/background/reopen, cancel, HTTP error, retry, shutdown/restart passed', flush=True)
            assert (legacy / 'untouched').read_text() == 'controlled legacy sentinel'
            assert len(list(legacy.iterdir())) == 1
            print(json.dumps({'appId': manifest['appId'], 'version': manifest['version'], 'target': manifest['target'], 'sha256': expected_hash, 'providerRequests': len(Provider.requests), 'historicalFixtureUntouched': True}), flush=True)
        finally:
            if client:
                client.close()
            if process and process.poll() is None:
                process.send_signal(signal.SIGINT)
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            provider.shutdown()
            provider.server_close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('package', type=pathlib.Path)
    parser.add_argument('--verified-package-sha256', required=True)
    args = parser.parse_args()
    run(args.package, args.verified_package_sha256)
