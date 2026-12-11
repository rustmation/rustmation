from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from time import sleep


DELAYS = {"/fast": 0.020, "/equal": 0.100, "/slow": 0.250}


class Fixture(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    disable_nagle_algorithm = True

    def do_GET(self):
        delay = DELAYS.get(self.path)
        if delay is None:
            self.send_error(404)
            return
        sleep(delay)
        body = b'{"ok":true}'
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    ThreadingHTTPServer(("", 8080), Fixture).serve_forever()
