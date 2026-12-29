package app.omnimea

import android.app.Activity
import android.content.Context
import android.content.pm.PackageManager
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import java.util.concurrent.atomic.AtomicBoolean
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import androidx.annotation.RequiresApi
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.security.KeyStore
import java.util.Locale
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

@InvokeArg
class NameArgs {
  lateinit var name: String
}

@InvokeArg
class StoreArgs {
  lateinit var name: String
  lateinit var secret: String
}

/**
 * Quick unlock: the vault's key, encrypted with an AES-256-GCM key of the Android Keystore and
 * gated by the system's biometric prompt (fingerprint / biometrics).
 *
 * - Mode "s" (strong, preferred): Keystore key requires BIOMETRIC_STRONG per-use authentication
 *   bound to BiometricPrompt.CryptoObject (newly enrolled fingerprints invalidate it).
 * - Mode "w" (fallback for Class 2 / BIOMETRIC_WEAK sensors, e.g. optical under-display scanners):
 *   Keystore key stays hardware-backed inside AndroidKeyStore, while BiometricPrompt verifies the
 *   user with BIOMETRIC_WEAK before decrypting/encrypting.
 *
 * Rejections with code "missing" mean "no such entry" (also when the key was invalidated).
 */
@TauriPlugin
class QuickUnlockPlugin(private val activity: Activity) : Plugin(activity) {
  private val tag = "OmnimeaBio"
  private val prefs = activity.getSharedPreferences("quick_unlock", Context.MODE_PRIVATE)
  private val ru = Locale.getDefault().language == "ru"

  private fun alias(name: String) = "quick-unlock:$name"

  private fun keystore() = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

  private fun forget(name: String) {
    prefs.edit().remove(name).apply()
    try {
      keystore().deleteEntry(alias(name))
    } catch (_: Exception) {}
  }

  /** Whether it is on; rejected as "unsupported" when the phone has no biometrics enrolled. */
  @Command
  fun has(invoke: Invoke) {
    val name = invoke.parseArgs(NameArgs::class.java).name
    if (!enrolled()) return invoke.reject("no fingerprint is enrolled on this phone", "unsupported")
    val on = try {
      prefs.contains(name) && keystore().containsAlias(alias(name))
    } catch (e: Exception) {
      Log.w(tag, "has check failed: ${e.message}")
      false
    }
    invoke.resolve(JSObject().put("on", on))
  }

  @Command
  fun delete(invoke: Invoke) {
    val name = invoke.parseArgs(NameArgs::class.java).name
    val had = prefs.contains(name)
    forget(name)
    invoke.resolve(JSObject().put("had", had))
  }

  @Command
  fun store(invoke: Invoke) {
    val args = invoke.parseArgs(StoreArgs::class.java)
    if (Build.VERSION.SDK_INT < 28) return invoke.reject("needs Android 9 or later", "unsupported")
    if (!enrolled()) {
      return invoke.reject("add a fingerprint in the phone's settings first", "unsupported")
    }

    forget(args.name)
    val strongCipher = if (strongEnrolled()) {
      try {
        Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, newKey(args.name, strongAuth = true)) }
      } catch (e: Exception) {
        Log.w(tag, "strong keystore key init failed, falling back if weak available: ${e.message}")
        forget(args.name)
        null
      }
    } else null

    if (strongCipher != null) {
      authenticateStrong(invoke, strongCipher) { done ->
        val raw = Base64.decode(args.secret, Base64.NO_WRAP)
        try {
          val sealed = done.doFinal(raw)
          prefs.edit().putString(args.name, "s:" + b64(done.iv) + ":" + b64(sealed)).apply()
          invoke.resolve()
        } finally {
          raw.fill(0)
        }
      }
      return
    }

    if (!weakEnrolled()) {
      return invoke.reject("add a fingerprint in the phone's settings first", "unsupported")
    }

    val key = try {
      newKey(args.name, strongAuth = false)
    } catch (e: Exception) {
      return invoke.reject(e.message ?: e.toString(), "unsupported")
    }

    authenticateWeak(invoke) {
      val cipher = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, key) }
      val raw = Base64.decode(args.secret, Base64.NO_WRAP)
      try {
        val sealed = cipher.doFinal(raw)
        prefs.edit().putString(args.name, "w:" + b64(cipher.iv) + ":" + b64(sealed)).apply()
        invoke.resolve()
      } finally {
        raw.fill(0)
      }
    }
  }

  @Command
  fun load(invoke: Invoke) {
    val name = invoke.parseArgs(NameArgs::class.java).name
    val saved = prefs.getString(name, null)?.split(":")
    val key = try {
      keystore().getKey(alias(name), null) as SecretKey?
    } catch (e: Exception) {
      Log.w(tag, "keystore getKey failed: ${e.message}")
      null
    }
    if (saved == null || key == null || Build.VERSION.SDK_INT < 28) {
      return invoke.reject("no quick unlock", "missing")
    }

    // Parse "s:iv:ct", "w:iv:ct", or legacy "iv:ct" (strong).
    val mode: String
    val ivB64: String
    val ctB64: String
    when (saved.size) {
      2 -> {
        mode = "s"
        ivB64 = saved[0]
        ctB64 = saved[1]
      }
      3 -> {
        mode = saved[0]
        ivB64 = saved[1]
        ctB64 = saved[2]
      }
      else -> return invoke.reject("no quick unlock", "missing")
    }

    val iv = Base64.decode(ivB64, Base64.NO_WRAP)
    val ct = Base64.decode(ctB64, Base64.NO_WRAP)

    if (mode == "w") {
      authenticateWeak(invoke) {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding").apply {
          init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, iv))
        }
        val secret = cipher.doFinal(ct)
        try {
          invoke.resolve(JSObject().put("secret", b64(secret)))
        } finally {
          secret.fill(0)
        }
      }
      return
    }

    val cipher = try {
      Cipher.getInstance("AES/GCM/NoPadding").apply {
        init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, iv))
      }
    } catch (e: KeyPermanentlyInvalidatedException) {
      // A fingerprint was added or removed: the key is gone for good, the password is needed.
      forget(name)
      return invoke.reject("the phone's fingerprints changed", "missing")
    } catch (e: Exception) {
      Log.w(tag, "cipher decrypt init failed: ${e.message}")
      return invoke.reject(e.message ?: e.toString(), "missing")
    }
    authenticateStrong(invoke, cipher) { done ->
      val secret = done.doFinal(ct)
      try {
        invoke.resolve(JSObject().put("secret", b64(secret)))
      } finally {
        secret.fill(0)
      }
    }
  }

  @Suppress("DEPRECATION")
  private fun strongEnrolled(): Boolean {
    if (Build.VERSION.SDK_INT < 28) return false
    if (Build.VERSION.SDK_INT == 28) {
      return activity.packageManager.hasSystemFeature(PackageManager.FEATURE_FINGERPRINT)
    }
    return try {
      val manager = activity.getSystemService(BiometricManager::class.java) ?: return false
      val ans = if (Build.VERSION.SDK_INT >= 30) {
        manager.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG)
      } else {
        manager.canAuthenticate()
      }
      Log.d(tag, "canAuthenticate(STRONG)=$ans")
      ans == BiometricManager.BIOMETRIC_SUCCESS
    } catch (e: Exception) {
      Log.w(tag, "strongEnrolled error: ${e.message}")
      false
    }
  }

  private fun weakEnrolled(): Boolean {
    if (Build.VERSION.SDK_INT < 30) return false
    return try {
      val manager = activity.getSystemService(BiometricManager::class.java) ?: return false
      val ans = manager.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_WEAK)
      Log.d(tag, "canAuthenticate(WEAK)=$ans")
      ans == BiometricManager.BIOMETRIC_SUCCESS
    } catch (e: Exception) {
      Log.w(tag, "weakEnrolled error: ${e.message}")
      false
    }
  }

  private fun enrolled(): Boolean = strongEnrolled() || weakEnrolled()

  @RequiresApi(28)
  private fun newKey(name: String, strongAuth: Boolean): SecretKey {
    val spec = KeyGenParameterSpec.Builder(alias(name), KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .setKeySize(256)
    if (strongAuth) {
      spec.setUserAuthenticationRequired(true)
      spec.setInvalidatedByBiometricEnrollment(true)
      if (Build.VERSION.SDK_INT >= 30) {
        spec.setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
      }
    }
    return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
      init(spec.build())
      generateKey()
    }
  }

  @RequiresApi(28)
  private fun authenticateStrong(invoke: Invoke, cipher: Cipher, then: (Cipher) -> Unit) {
    val settled = AtomicBoolean(false)
    val signal = CancellationSignal()
    val handler = Handler(Looper.getMainLooper())
    val timeout = Runnable {
      if (settled.compareAndSet(false, true)) {
        signal.cancel()
        invoke.reject("cancelled", "cancelled")
      }
    }
    handler.postDelayed(timeout, 60_000)
    fun rejectOnce(msg: String, code: String) {
      handler.removeCallbacks(timeout)
      if (settled.compareAndSet(false, true)) invoke.reject(msg, code)
    }
    activity.runOnUiThread {
      try {
        val executor = activity.mainExecutor
        val cancel = if (ru) "Пароль" else "Password"
        val prompt = BiometricPrompt.Builder(activity)
          .setTitle("Omnimea")
          .setSubtitle(if (ru) "Открыть хранилище по отпечатку" else "Open the vault with your fingerprint")
          .setNegativeButton(cancel, executor) { _, _ -> rejectOnce("cancelled", "cancelled") }
        if (Build.VERSION.SDK_INT >= 30) {
          prompt.setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_STRONG)
        }
        prompt.build().authenticate(
          BiometricPrompt.CryptoObject(cipher),
          signal,
          executor,
          object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
              handler.removeCallbacks(timeout)
              if (!settled.compareAndSet(false, true)) return
              try {
                then(result.cryptoObject?.cipher ?: cipher)
              } catch (e: Exception) {
                invoke.reject(e.message ?: e.toString(), "failed")
              }
            }

            override fun onAuthenticationError(code: Int, message: CharSequence) {
              val cancelled = code == BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED || code == BiometricPrompt.BIOMETRIC_ERROR_CANCELED
              if (cancelled) rejectOnce("cancelled", "cancelled") else rejectOnce(message.toString(), "failed")
            }
          },
        )
      } catch (e: Exception) {
        rejectOnce(e.message ?: e.toString(), "failed")
      }
    }
  }

  @RequiresApi(28)
  private fun authenticateWeak(invoke: Invoke, then: () -> Unit) {
    val settled = AtomicBoolean(false)
    val signal = CancellationSignal()
    val handler = Handler(Looper.getMainLooper())
    val timeout = Runnable {
      if (settled.compareAndSet(false, true)) {
        signal.cancel()
        invoke.reject("cancelled", "cancelled")
      }
    }
    handler.postDelayed(timeout, 60_000)
    fun rejectOnce(msg: String, code: String) {
      handler.removeCallbacks(timeout)
      if (settled.compareAndSet(false, true)) invoke.reject(msg, code)
    }
    activity.runOnUiThread {
      try {
        val executor = activity.mainExecutor
        val cancel = if (ru) "Пароль" else "Password"
        val prompt = BiometricPrompt.Builder(activity)
          .setTitle("Omnimea")
          .setSubtitle(if (ru) "Открыть хранилище по отпечатку" else "Open the vault with your fingerprint")
          .setNegativeButton(cancel, executor) { _, _ -> rejectOnce("cancelled", "cancelled") }
        if (Build.VERSION.SDK_INT >= 30) {
          prompt.setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_WEAK)
        }
        prompt.build().authenticate(
          signal,
          executor,
          object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
              handler.removeCallbacks(timeout)
              if (!settled.compareAndSet(false, true)) return
              try {
                then()
              } catch (e: Exception) {
                invoke.reject(e.message ?: e.toString(), "failed")
              }
            }

            override fun onAuthenticationError(code: Int, message: CharSequence) {
              val cancelled = code == BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED || code == BiometricPrompt.BIOMETRIC_ERROR_CANCELED
              if (cancelled) rejectOnce("cancelled", "cancelled") else rejectOnce(message.toString(), "failed")
            }
          },
        )
      } catch (e: Exception) {
        rejectOnce(e.message ?: e.toString(), "failed")
      }
    }
  }

  private fun b64(bytes: ByteArray) = Base64.encodeToString(bytes, Base64.NO_WRAP)
}
