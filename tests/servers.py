# /// script
# requires-python = ">=3.11"
# dependencies = ["pyftpdlib>=2,<3", "pyopenssl", "asyncssh", "wsgidav>=4,<5", "defusedxml", "cheroot"]
# ///
"""Run disposable, loopback-only interoperability tests with `uv run tests/servers.py`."""
import asyncio
import os
import subprocess
import tempfile
import threading
from pathlib import Path
from cheroot.wsgi import Server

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
    subprocess.run(['openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes',
                    '-days', '1', '-subj', '/CN=localhost', '-addext', 'subjectAltName=IP:127.0.0.1',
                    '-addext', 'basicConstraints=critical,CA:FALSE',
                    '-keyout', str(key), '-out', str(cert)], check=True, stderr=subprocess.DEVNULL)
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

    env = dict(os.environ, FILEKONG_CA=str(cert))
    for handler in (Plain, Explicit, Implicit):
        server = FTPServer(('127.0.0.1', 0), handler, ioloop=IOLoop())
        env['FILEKONG_' + handler.__name__.upper()] = str(server.socket.getsockname()[1])
        threading.Thread(target=server.serve_forever, kwargs={'handle_exit':False}, daemon=True).start()
    dav = WsgiDAVApp({'provider_mapping':{'/':str(files)},'simple_dc':{'user_mapping':{'*':True}},'verbose':0})
    web = Server(('127.0.0.1', 0), dav)
    web.prepare()
    threading.Thread(target=web.serve, daemon=True).start()
    env['FILEKONG_DAV'] = str(web.bind_addr[1])
    async with await asyncssh.create_server(Account, '127.0.0.1', 0,
            server_host_keys=[asyncssh.generate_private_key('ssh-ed25519')],
            sftp_factory=lambda channel: asyncssh.SFTPServer(channel, chroot=str(files))) as ssh:
        env['FILEKONG_SFTP'] = str(ssh.get_port())
        child = await asyncio.create_subprocess_exec('cargo','test','--quiet','-p','filekong-providers',
                '--test','roundtrip','--','--ignored','--nocapture',env=env)
        status = await child.wait()
        web.stop()
        raise SystemExit(status)


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as directory:
        asyncio.run(run(Path(directory)))
