package com.llmstats.android.data

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Stores the server bearer token encrypted at rest with a hardware-backed key.
 *
 * Why not `EncryptedSharedPreferences` (jetpack security-crypto): that library is
 * deprecated, its default key alias is shipped publicly, and it stores the
 * master key in SharedPreferences next to the ciphertext. Doing the same thing
 * with an explicit Keystore key and AES-GCM is shorter, has no deprecated API, and
 * keeps the plaintext out of every backup — which is the point, because this token
 * authorizes writes to the whole server.
 *
 * The token is never logged and never placed in a notification or a PendingIntent.
 */
class TokenStore(context: Context) : TokenProvider {

    private val file = File(context.noBackupFilesDir, "token.bin")

    override fun load(): String? {
        val blob = runCatching { file.readBytes() }.getOrNull() ?: return null
        return runCatching { decrypt(blob) }.getOrNull()
    }

    fun save(token: String) {
        val trimmed = token.trim()
        if (trimmed.isEmpty()) {
            clear()
            return
        }
        runCatching {
            file.parentFile?.mkdirs()
            file.writeBytes(encrypt(trimmed))
        }
    }

    fun clear() {
        runCatching { file.delete() }
    }

    /** True when a token exists, without exposing it. */
    fun isConfigured(): Boolean = file.length() > 0

    private fun encrypt(plaintext: String): ByteArray {
        val cipher = Cipher.getInstance(TRANSFORMATION).apply {
            init(Cipher.ENCRYPT_MODE, key())
        }
        val ciphertext = cipher.doFinal(plaintext.toByteArray(Charsets.UTF_8))
        // iv length is fixed by GCM with the spec below, so a plain concat is safe.
        return cipher.iv + ciphertext
    }

    private fun decrypt(blob: ByteArray): String {
        require(blob.size > IV_LENGTH) { "token blob is truncated" }
        val iv = blob.copyOfRange(0, IV_LENGTH)
        val ciphertext = blob.copyOfRange(IV_LENGTH, blob.size)
        val cipher = Cipher.getInstance(TRANSFORMATION).apply {
            init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG_BITS, iv))
        }
        return String(cipher.doFinal(ciphertext), Charsets.UTF_8)
    }

    private fun key(): SecretKey {
        val store = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }

        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(
                ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                // No biometric/app-usage gate: the badge must update while the
                // user is not interacting with the app.
                .setRandomizedEncryptionRequired(true)
                .build(),
        )
        return generator.generateKey()
    }

    private operator fun ByteArray.plus(other: ByteArray): ByteArray =
        copyOf(size + other.size).also {
            System.arraycopy(this, 0, it, 0, size)
            System.arraycopy(other, 0, it, size, other.size)
        }

    private companion object {
        const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val ALIAS = "com.llmstats.android.server_token"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val TAG_BITS = 128
        const val IV_LENGTH = 12
    }
}
