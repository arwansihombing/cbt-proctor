package com.proctor.exam

/**
 * T21: Deterministic pure-Kotlin helper to apply per-session question and option scrambling.
 */
object ScrambleHelper {
    fun orderStubs(
        stubs: List<QuestionStub>,
        questionOrder: List<String>,
    ): List<QuestionStub> {
        if (questionOrder.isEmpty()) return stubs
        val byId = stubs.associateBy { it.id }
        val ordered = ArrayList<QuestionStub>(stubs.size)
        val seen = HashSet<String>()
        var displayNum = 1
        for (qid in questionOrder) {
            val st = byId[qid] ?: continue
            if (seen.add(qid)) {
                ordered.add(st.copy(number = displayNum++))
            }
        }
        for (st in stubs) {
            if (seen.add(st.id)) {
                ordered.add(st.copy(number = displayNum++))
            }
        }
        return ordered
    }

    fun orderOptions(
        questionId: String,
        options: List<ExamOption>,
        optionOrder: Map<String, List<String>>,
    ): List<ExamOption> {
        val keys = optionOrder[questionId] ?: return options
        if (keys.isEmpty()) return options
        val byKey = options.associateBy { it.key }
        val ordered = ArrayList<ExamOption>(options.size)
        val seen = HashSet<String>()
        for (k in keys) {
            val opt = byKey[k] ?: continue
            if (seen.add(k)) ordered.add(opt)
        }
        for (opt in options) {
            if (seen.add(opt.key)) ordered.add(opt)
        }
        return ordered
    }
}
