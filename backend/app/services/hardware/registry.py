from collections import Counter
from datetime import datetime, timezone
from threading import Lock
from app.core.config import settings
from app.schemas.hardware import (
    CapabilityEntry,
    CapabilityState,
    HardwareCapabilitiesResponse,
)


class HardwareCapabilityRegistry:
    def __init__(self) -> None:
        self._lock = Lock()
        self._entries: dict[str, CapabilityEntry] = {}
        self._updated_at: datetime = datetime.now(timezone.utc)

    def clear(self) -> None:
        with self._lock:
            self._entries.clear()
            self._updated_at = datetime.now(timezone.utc)

    def register(
        self,
        capability_id: str,
        category: str,
        display_name: str,
        state: CapabilityState,
        provider: str,
        reason: str | None = None,
    ) -> CapabilityEntry:
        now = datetime.now(timezone.utc)
        entry = CapabilityEntry(
            capability_id=capability_id,
            category=category,
            display_name=display_name,
            state=state,
            provider=provider,
            reason=reason,
            last_checked_at=now,
            contract_version=settings.protocol_version,
        )
        with self._lock:
            self._entries[capability_id] = entry
            self._updated_at = now
        return entry

    def get(self, capability_id: str) -> CapabilityEntry | None:
        with self._lock:
            return self._entries.get(capability_id)

    def snapshot(self) -> HardwareCapabilitiesResponse:
        with self._lock:
            items = list(self._entries.values())
            updated_at = self._updated_at

        counts = Counter(item.state.value for item in items)
        summary = {state.value: counts.get(state.value, 0) for state in CapabilityState}
        return HardwareCapabilitiesResponse(
            contract_version=settings.protocol_version,
            updated_at=updated_at,
            summary_by_state=summary,
            capabilities=items,
        )
