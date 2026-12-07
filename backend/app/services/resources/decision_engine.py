from __future__ import annotations

from collections import deque
from datetime import datetime, timezone
from app.schemas.resources import (
    DecisionOutcomeStatus,
    OperationalProfileId,
    ResourceDecisionRecord,
)


class ResourceDecisionEngine:
    """Registra decisões operacionais explicáveis e auditáveis em histórico limitado em memória."""

    def __init__(self, max_history: int = 500) -> None:
        self._max_history = max(20, min(500, max_history))
        self._records: deque[ResourceDecisionRecord] = deque(maxlen=self._max_history)
        self._counter = 0

    def reset(self, max_history: int = 500) -> None:
        self._max_history = max(20, min(500, max_history))
        self._records = deque(maxlen=self._max_history)
        self._counter = 0

    def set_max_history(self, max_history: int) -> None:
        bounded = max(20, min(500, max_history))
        if bounded != self._max_history:
            existing = list(self._records)[-bounded:]
            self._max_history = bounded
            self._records = deque(existing, maxlen=bounded)

    @property
    def max_history(self) -> int:
        return self._max_history

    def record(
        self,
        *,
        origin: str,
        reason: str,
        previous_profile: OperationalProfileId,
        recommended_profile: OperationalProfileId,
        applied_profile: OperationalProfileId,
        outcome: DecisionOutcomeStatus,
        evidence: list[str],
        result_summary: str,
        recovery_condition: str,
    ) -> ResourceDecisionRecord:
        self._counter += 1
        entry = ResourceDecisionRecord(
            decision_id=f"Decisão {self._counter:04d}",
            timestamp=datetime.now(timezone.utc).isoformat(),
            origin=origin,
            reason=reason,
            previous_profile=previous_profile,
            recommended_profile=recommended_profile,
            applied_profile=applied_profile,
            outcome=outcome,
            evidence=list(evidence),
            result_summary=result_summary,
            recovery_condition=recovery_condition,
        )
        self._records.append(entry)
        return entry

    def list_decisions(self, limit: int = 100) -> list[ResourceDecisionRecord]:
        bounded = max(1, min(self._max_history, limit))
        return list(reversed(list(self._records)[-bounded:]))

    def total_recorded(self) -> int:
        return self._counter