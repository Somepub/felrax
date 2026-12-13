package ee.felrax.runtime

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

object ProfileProtection {
    @Volatile
    private var cachedKey: SecretKey? = null

    @JvmStatic
    fun protect(plaintext: ByteArray): ByteArray = try {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key())
        cipher.iv + cipher.doFinal(plaintext)
    } finally {
        plaintext.fill(0)
    }

    @JvmStatic
    fun unprotect(protected: ByteArray): ByteArray {
        require(protected.size > NONCE_BYTES + 16) { "Protected profile is truncated" }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(
            Cipher.DECRYPT_MODE,
            key(),
            GCMParameterSpec(128, protected.copyOfRange(0, NONCE_BYTES)),
        )
        return cipher.doFinal(protected.copyOfRange(NONCE_BYTES, protected.size))
    }

    private fun key(): SecretKey {
        cachedKey?.let { return it }
        return synchronized(this) {
            cachedKey?.let { return@synchronized it }
            val keyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
            val key = (keyStore.getKey(KEY_ALIAS, null) as? SecretKey)
                ?: KeyGenerator.getInstance(
                    KeyProperties.KEY_ALGORITHM_AES,
                    "AndroidKeyStore",
                ).run {
                    init(
                        KeyGenParameterSpec.Builder(
                            KEY_ALIAS,
                            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
                        )
                            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                            .setKeySize(256)
                            .build(),
                    )
                    generateKey()
                }
            cachedKey = key
            key
        }
    }

    // This non-exportable key is device-bound, so its ciphertext cannot be restored elsewhere.
    private const val KEY_ALIAS = "felrax.profile.v1"
    private const val NONCE_BYTES = 12
}
