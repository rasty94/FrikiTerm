package io.github.rasty94.frikiterm

import android.os.Bundle
import androidx.activity.enableEdgeToEdge
import io.crates.keyring.Keyring

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Después de super.onCreate: ahí se carga la biblioteca de Rust. Secretos en el Keystore.
    Keyring.initializeNdkContext(applicationContext)
  }
}
