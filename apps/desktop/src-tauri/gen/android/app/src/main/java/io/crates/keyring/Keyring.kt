package io.crates.keyring

import android.content.Context

// Puente que exige android-native-keyring-store: inicia ndk-context, que Tauri no inicia.
// La función nativa vive en libfriki_desktop_lib.so, que Tauri ya carga en WryActivity.
class Keyring {
    companion object {
        external fun initializeNdkContext(context: Context)
    }
}
