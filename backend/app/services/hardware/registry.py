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
        self._revision: int = 0
        self._is_stale: bool = False
        self._stale_reason: str | None = None

    @property
    def revision(self) -> int:
        with self._lock:
            return self._revision

    @property
    def is_stale(self) -> bool:
        with self._lock:
            return self._is_stale

    def clear(self) -> None:
        with self._lock:
            self._entries.clear()
            self._updated_at = datetime.now(timezone.utc)
            self._revision = 0
            self._is_stale = False
            self._stale_reason = None

    def build_entry(
        self,
        capability_id: str,
        category: str,
        display_name: str,
        state: CapabilityState,
        provider: str,
        reason: str | None = None,
        checked_at: datetime | None = None,
    ) -> CapabilityEntry:
        return CapabilityEntry(
            capability_id=capability_id,
            category=category,
            display_name=display_name,
            state=state,
            provider=provider,
            reason=reason,
            last_checked_at=checked_at or datetime.now(timezone.utc),
            contract_version=settings.protocol_version,
        )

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
        entry = self.build_entry(
            capability_id=capability_id,
            category=category,
            display_name=display_name,
            state=state,
            provider=provider,
            reason=reason,
            checked_at=now,
        )
        with self._lock:
            self._entries[capability_id] = entry
            self._updated_at = now
        return entry

    def replace_all(self, entries: list[CapabilityEntry]) -> int:
        now = datetime.now(timezone.utc)
        new_map = {item.capability_id: item for item in entries}
        with self._lock:
            self._entries = new_map
            self._updated_at = now
            self._revision += 1
            self._is_stale = False
            self._stale_reason = None
            return self._revision

    def mark_stale(self, reason: str) -> None:
        with self._lock:
            self._is_stale = True
            self._stale_reason = reason

    def get(self, capability_id: str) -> CapabilityEntry | None:
        with self._lock:
            return self._entries.get(capability_id)

    def snapshot(self) -> HardwareCapabilitiesResponse:
        with self._lock:
            items = list(self._entries.values())
            updated_at = self._updated_at
            revision = self._revision
            is_stale = self._is_stale
            stale_reason = self._stale_reason

        counts = Counter(item.state.value for item in items)
        summary = {state.value: counts.get(state.value, 0) for state in CapabilityState}
        return HardwareCapabilitiesResponse(
            contract_version=settings.protocol_version,
            revision=revision,
            is_stale=is_stale,
            stale_reason=stale_reason,
            updated_at=updated_at,
            summary_by_state=summary,
            capabilities=items,
        )
