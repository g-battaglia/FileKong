# /// script
# requires-python = ">=3.11"
# dependencies = ["pyftpdlib>=2,<3", "pyopenssl", "asyncssh", "wsgidav>=4,<5", "defusedxml", "cheroot", "moto[server]>=5.1,<6"]
# ///
"""Run disposable, loopback-only interoperability tests with `uv run tests/servers.py`."""
import asyncio
import os
import subprocess
import tempfile
import threading
from pathlib import Path
from cheroot.wsgi import Server
from cheroot.ssl.builtin import BuiltinSSLAdapter
from moto.server import create_backend_app
from werkzeug.test import Client

import asyncssh
from pyftpdlib.authorizers import DummyAuthorizer
from pyftpdlib.handlers import FTPHandler, TLS_FTPHandler
from pyftpdlib.ioloop import IOLoop
from pyftpdlib.servers import FTPServer
from wsgidav.wsgidav_app import WsgiDAVApp


class Account(asyncssh.SSHServer):
    """Ephemeral SSH account restricted to the test directory."""

    def password_auth_supported(self):
        return True

    def validate_password(self, username, password):
        return (username, password) == ('tester', 'fixture')


async def run(root):
    cert, key = root / 'cert.pem', root / 'key.pem'
    ca = root / 'ca.pem'
    def openssl(*args):
        subprocess.run(['openssl', *args], cwd=root, check=True, stderr=subprocess.DEVNULL)
    openssl('req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '2',
            '-subj', '/CN=FileKong local test CA', '-addext', 'basicConstraints=critical,CA:TRUE',
            '-keyout', 'ca.key', '-out', 'ca.pem')
    openssl('req', '-new', '-newkey', 'rsa:2048', '-nodes', '-subj', '/CN=localhost',
            '-keyout', 'key.pem', '-out', 'leaf.csr')
    (root / 'ext').write_text('subjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\nbasicConstraints=CA:FALSE\n')
    openssl('x509', '-req', '-in', 'leaf.csr', '-CA', 'ca.pem', '-CAkey', 'ca.key',
            '-CAcreateserial', '-days', '1', '-out', 'cert.pem', '-extfile', 'ext')
    files = root / 'files'
    files.mkdir()
    auth = DummyAuthorizer()
    auth.add_user('tester', 'fixture', str(files), perm='elradfmwMT')

    class Plain(FTPHandler):
        authorizer = auth

    class Explicit(TLS_FTPHandler):
        authorizer = auth
        certfile, keyfile = str(cert), str(key)
        tls_control_required = tls_data_required = True

    class Implicit(Explicit):
        def handle(self):
            self.secure_connection(self.ssl_context)
            self._pbsz = self._prot = False

        def handle_ssl_established(self):
            super().handle_ssl_established()
            self.respond('220 Implicit FTPS ready')

    env = dict(os.environ, FILEKONG_CA=str(ca))
    for handler in (Plain, Explicit, Implicit):
        server = FTPServer(('127.0.0.1', 0), handler, ioloop=IOLoop())
        env['FILEKONG_' + handler.__name__.upper()] = str(server.socket.getsockname()[1])
        threading.Thread(target=server.serve_forever, kwargs={'handle_exit':False}, daemon=True).start()
    dav = WsgiDAVApp({'provider_mapping':{'/':str(files)},'simple_dc':{'user_mapping':{'*':True}},'verbose':0})
    web = Server(('127.0.0.1', 0), dav)
    web.prepare()
    threading.Thread(target=web.serve, daemon=True).start()
    env['FILEKONG_DAV'] = str(web.bind_addr[1])
    # Never install the fixture certificate in the machine trust store.
    s3 = create_backend_app('s3')
    assert Client(s3).put('/filekong-test', headers={'Host': '127.0.0.1'}).status_code == 200
    secure = []
    for name, service in [('DAVS', dav), ('S3', s3)]:
        server = Server(('127.0.0.1', 0), service)
        server.ssl_adapter = BuiltinSSLAdapter(str(cert), str(key))
        server.prepare()
        threading.Thread(target=server.serve, daemon=True).start()
        env['FILEKONG_' + name] = str(server.bind_addr[1])
        secure.append(server)
    async with await asyncssh.create_server(Account, '127.0.0.1', 0,
            server_host_keys=[asyncssh.generate_private_key('ssh-ed25519')],
            sftp_factory=lambda channel: asyncssh.SFTPServer(channel, chroot=str(files))) as ssh:
        env['FILEKONG_SFTP'] = str(ssh.get_port())
        child = await asyncio.create_subprocess_exec('cargo','test','--quiet','-p','filekong-providers',
                '--test','roundtrip','--','--ignored','--nocapture',env=env)
        status = await child.wait()
        if status == 0:
            # Exercise the real desktop folder and deletion commands in this chroot.
            (files / 'outline').mkdir()
            review = files / 'review'
            review.mkdir()
            for name in ('a.txt', 'b.txt', 'keep.txt'):
                (review / name).write_text(name)
            child = await asyncio.create_subprocess_exec(
                'cargo', 'test', '--locked', '-p', 'filekong', 'sftp_',
                '--', '--ignored', env=env)
            status = await child.wait()
            if status == 0:
                assert list(review.iterdir()) == [review / 'keep.txt']
                assert (files / 'outline' / 'Ferie 2026').is_dir()
                assert not (files / 'Ferie 2026').exists()
        for endpoint in [web, *secure]:
            endpoint.stop()
        raise SystemExit(status)


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as directory:
        asyncio.run(run(Path(directory)))
