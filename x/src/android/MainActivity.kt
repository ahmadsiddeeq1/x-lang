// The X app runtime for Android: the one activity. The screens are in assets/app.json.
package x.app

import android.net.Uri
import android.os.Bundle
import android.webkit.MimeTypeMap
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts

class MainActivity : ComponentActivity() {
    private var onPick: ((Uri?) -> Unit)? = null
    private val getOne = registerForActivityResult(ActivityResultContracts.GetContent()) { done(it) }
    private val openDoc = registerForActivityResult(ActivityResultContracts.OpenDocument()) { done(it) }

    private fun done(u: Uri?) {
        val f = onPick
        onPick = null
        f?.invoke(u)
    }

    /** `photo.pick()`: one type (like image/png) opens the gallery or files; several (".pdf,.png") open files. */
    fun pick(accept: String, cb: (Uri?) -> Unit) {
        onPick?.invoke(null)
        onPick = cb
        val types = accept.split(',').map { it.trim() }.filter { it.isNotEmpty() }.map {
            if (it.startsWith(".")) MimeTypeMap.getSingleton().getMimeTypeFromExtension(it.substring(1).lowercase()) ?: "*/*" else it
        }.distinct()
        if (types.size <= 1) getOne.launch(types.firstOrNull() ?: "*/*") else openDoc.launch(types.toTypedArray())
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        if (!A.loaded) A.load(assets.open("app.json").bufferedReader().use { it.readText() })
        Rt.activity = this
        Rt.init(this)
        setContent { XApp() }
    }

    override fun onDestroy() {
        if (Rt.activity === this) Rt.activity = null
        super.onDestroy()
    }
}
