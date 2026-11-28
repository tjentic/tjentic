"""External tracker fixtures for the installed item creation check."""

import base64
import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PAT = "fixture-only"


class Boards(ThreadingHTTPServer):
    def __init__(self) -> None:
        self.titles: list[str] = []
        self.requests = 0
        super().__init__(("127.0.0.1", 0), BoardsHandler)

    @property
    def collection(self) -> str:
        return f"http://127.0.0.1:{self.server_port}/contoso"


class BoardsHandler(BaseHTTPRequestHandler):
    server: Boards

    def log_request(self, code: int | str = "-", size: int | str = "-") -> None:
        self.server.requests += 1
        super().log_request(code, size)

    def do_POST(self) -> None:
        if self.path != "/contoso/Web/_apis/wit/workitems/$Task?api-version=7.1":
            self.send_error(404)
            return
        expected = base64.b64encode(f":{PAT}".encode()).decode()
        if self.headers.get("Authorization") != f"Basic {expected}":
            self.send_error(403)
            return
        operations = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        title = next(
            op["value"] for op in operations if op["path"] == "/fields/System.Title"
        )
        self.server.titles.append(title)
        work_id = len(self.server.titles)
        url = f"{self.server.collection}/Web/_workitems/edit/{work_id}"
        response = json.dumps(
            {
                "id": work_id,
                "rev": 1,
                "fields": {"System.Title": title},
                "_links": {"html": {"href": url}},
            }
        ).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(response)))
        self.end_headers()
        self.wfile.write(response)
