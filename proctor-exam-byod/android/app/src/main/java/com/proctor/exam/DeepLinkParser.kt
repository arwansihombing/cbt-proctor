package com.proctor.exam

import java.net.URI
import java.net.URLDecoder

data class ParsedDeepLink(
    val examId: String,
    val token: String,
    val serverBaseUrl: String,
    val host: String,
)

/**
 * Decision D5 / T15: Pure-Kotlin parser for hybrid App Links and custom `cbt://` deep links.
 * Supports:
 * - `https://<tenant>.cbt.dinas.id/ujian/<exam_id>?t=<token>`
 * - `cbt://exam/<exam_id>?host=<tenant_host>&t=<token>`
 */
object DeepLinkParser {
    fun parse(rawUri: String?): ParsedDeepLink? {
        if (rawUri.isNullOrBlank()) return null
        return try {
            val uri = URI(rawUri.trim())
            val scheme = uri.scheme?.lowercase() ?: return null
            val host = uri.host?.lowercase() ?: return null
            val params = parseQueryParams(uri.rawQuery)
            val token = params["t"].orEmpty().trim()
            val segments = (uri.rawPath ?: "").split('/').filter { it.isNotBlank() }

            when {
                scheme == "https" && segments.size >= 2 && segments[0] == "ujian" -> {
                    val examId = segments[1].trim()
                    if (examId.isEmpty()) return null
                    val portPart = if (uri.port > 0 && uri.port != 443) ":${uri.port}" else ""
                    ParsedDeepLink(
                        examId = examId,
                        token = token,
                        serverBaseUrl = "https://$host$portPart",
                        host = host,
                    )
                }

                scheme == "cbt" && host == "exam" && segments.isNotEmpty() -> {
                    val examId = segments[0].trim()
                    if (examId.isEmpty()) return null
                    val tenantHost = params["host"]?.trim().orEmpty().ifEmpty { "cbt.dinas.id" }
                    val baseUrl = if (tenantHost.startsWith("https://") || tenantHost.startsWith("http://")) {
                        tenantHost.trimEnd('/')
                    } else {
                        "https://$tenantHost"
                    }
                    ParsedDeepLink(
                        examId = examId,
                        token = token,
                        serverBaseUrl = baseUrl,
                        host = tenantHost.removePrefix("https://").removePrefix("http://").trimEnd('/'),
                    )
                }

                else -> null
            }
        } catch (_: Exception) {
            null
        }
    }

    private fun parseQueryParams(rawQuery: String?): Map<String, String> {
        if (rawQuery.isNullOrBlank()) return emptyMap()
        val out = LinkedHashMap<String, String>()
        for (pair in rawQuery.split('&')) {
            val idx = pair.indexOf('=')
            if (idx <= 0) continue
            val k = URLDecoder.decode(pair.substring(0, idx), "UTF-8")
            val v = URLDecoder.decode(pair.substring(idx + 1), "UTF-8")
            out[k] = v
        }
        return out
    }
}
