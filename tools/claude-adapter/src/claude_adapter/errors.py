"""Errors shaped like the Anthropic API's ``{"type": "error", "error": {...}}`` body."""

STATUS_TO_TYPE = {
    400: "invalid_request_error",
    401: "authentication_error",
    403: "permission_error",
    404: "not_found_error",
    413: "request_too_large",
    429: "rate_limit_error",
    499: "cancelled_error",  # not an Anthropic API status: the request was cancelled (POST /v1/adapter/cancel or disconnect)
    500: "api_error",
    504: "timeout_error",
    529: "overloaded_error",
}


class AdapterError(Exception):
    def __init__(self, status: int, message: str, error_type: str | None = None, *, origin: str = "adapter"):
        super().__init__(message)
        self.status = status
        self.message = message
        self.origin = origin
        self.error_type = error_type or STATUS_TO_TYPE.get(status, "api_error")
        self.retry_after: int | None = None

    def body(self) -> dict:
        return {"type": "error", "error": {"type": self.error_type, "message": self.message, "origin": self.origin}}


def invalid(message: str) -> AdapterError:
    return AdapterError(400, message)
