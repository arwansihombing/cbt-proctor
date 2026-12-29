package com.proctor.exam

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class ProctorV2UnitTest {
    @Test
    fun deepLinkParserSupportsWildcardAppLinkAndCustomScheme() {
        val httpsLink = DeepLinkParser.parse("https://sman1.cbt.dinas.id/ujian/EX-2026-MTK-01?t=abc.def")
        assertNotNull(httpsLink)
        assertEquals("EX-2026-MTK-01", httpsLink!!.examId)
        assertEquals("abc.def", httpsLink.token)
        assertEquals("https://sman1.cbt.dinas.id", httpsLink.serverBaseUrl)

        val customLink = DeepLinkParser.parse("cbt://exam/EX-99?host=cbt.sman1.sch.id&t=tok123")
        assertNotNull(customLink)
        assertEquals("EX-99", customLink!!.examId)
        assertEquals("tok123", customLink.token)
        assertEquals("https://cbt.sman1.sch.id", customLink.serverBaseUrl)

        assertNull(DeepLinkParser.parse("ftp://evil.com/file"))
        assertNull(DeepLinkParser.parse(""))
    }

    @Test
    fun scrambleHelperAppliesDeterministicQuestionAndOptionOrder() {
        val stubs = listOf(
            QuestionStub(1, "q1", "multiple_choice"),
            QuestionStub(2, "q2", "multiple_choice"),
            QuestionStub(3, "q3", "essay"),
        )
        val ordered = ScrambleHelper.orderStubs(stubs, listOf("q3", "q1", "q2"))
        assertEquals(listOf("q3", "q1", "q2"), ordered.map { it.id })
        assertEquals(listOf(1, 2, 3), ordered.map { it.number })

        val opts = listOf(
            ExamOption("A", "One"),
            ExamOption("B", "Two"),
            ExamOption("C", "Three"),
        )
        val orderedOpts = ScrambleHelper.orderOptions("q1", opts, mapOf("q1" to listOf("C", "A", "B")))
        assertEquals(listOf("C", "A", "B"), orderedOpts.map { it.key })
    }

    @Test
    fun float32LittleEndianCodecRoundTrips128And512() {
        val v128 = FloatArray(128) { i -> i / 128.0f }
        val bytes128 = KeystoreCipher.floatArrayToLittleEndianBytes(v128)
        assertEquals(128 * 4, bytes128.size)
        assertArrayEquals(v128, KeystoreCipher.littleEndianBytesToFloatArray(bytes128), 1e-6f)

        val v512 = FloatArray(512) { i -> (i - 256) / 512.0f }
        val bytes512 = KeystoreCipher.floatArrayToLittleEndianBytes(v512)
        assertEquals(512 * 4, bytes512.size)
        assertArrayEquals(v512, KeystoreCipher.littleEndianBytesToFloatArray(bytes512), 1e-6f)
    }

    @Test
    fun technicalTermHoldsBothLanguages() {
        val tt = TechnicalTerm(termEn = "voltage", termId = "tegangan")
        assertEquals("voltage", tt.termEn)
        assertEquals("tegangan", tt.termId)
    }
}
