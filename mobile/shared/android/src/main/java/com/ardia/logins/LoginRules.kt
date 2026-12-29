package com.ardia.logins

enum class Readiness { READY, NOT_READY, UNKNOWN }

enum class StoredBinding { NONE, UNREADABLE, DAMAGED, BOUND_HERE, BOUND_ELSEWHERE }

enum class ViewState { UNREAD, SAME, CHANGED }

enum class Decision { REVOKE, HOLD, ACTIVATE }

data class LoginInputs(
    val confirmed: Boolean,
    val connected: Boolean,
    val stored: StoredBinding,
    val leftovers: Boolean?,
    val switchOn: Boolean,
    val capable: Readiness,
    val lock: Readiness,
    val key: Readiness,
    val view: ViewState,
)

object LoginRules {
    fun decide(inputs: LoginInputs): Decision = with(inputs) {
        when {
            !confirmed -> Decision.HOLD
            !connected -> Decision.REVOKE
            stored == StoredBinding.BOUND_ELSEWHERE -> Decision.REVOKE
            stored == StoredBinding.DAMAGED -> Decision.REVOKE
            !switchOn -> Decision.REVOKE
            capable == Readiness.NOT_READY -> Decision.REVOKE
            lock == Readiness.NOT_READY -> Decision.REVOKE
            stored == StoredBinding.BOUND_HERE && key == Readiness.NOT_READY -> Decision.REVOKE
            capable == Readiness.UNKNOWN -> Decision.HOLD
            lock == Readiness.UNKNOWN -> Decision.HOLD
            stored == StoredBinding.UNREADABLE -> Decision.HOLD
            stored == StoredBinding.BOUND_HERE && key == Readiness.UNKNOWN -> Decision.HOLD
            stored == StoredBinding.NONE && leftovers == null -> Decision.HOLD
            stored == StoredBinding.NONE && leftovers == true -> Decision.REVOKE
            view == ViewState.UNREAD -> Decision.HOLD
            view == ViewState.SAME && stored == StoredBinding.BOUND_HERE -> Decision.HOLD
            else -> Decision.ACTIVATE
        }
    }
}
