package io.github.bladdezz.metascrub.mobilefiles

import android.app.Activity
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import android.webkit.WebView
import androidx.activity.result.ActivityResult
import androidx.core.content.FileProvider
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File

@InvokeArg
class PickArgs {
  var source: String = "files"
  lateinit var destDir: String
}

@InvokeArg
class IncomingArgs {
  lateinit var destDir: String
}

@InvokeArg
class SaveArgs {
  lateinit var path: String
  lateinit var name: String
  var mimeType: String = "application/octet-stream"
}

@InvokeArg
class ShareArgs {
  var paths: Array<String> = arrayOf()
  var mimeType: String = "*/*"
}

/**
 * Picks, saves, shares and receives files for MetaScrub.
 *
 * Everything the Rust side sees is a plain file in the app's cache directory:
 * content:// URIs from the pickers and from other apps' share sheets are
 * copied there first.
 */
@TauriPlugin
class MobileFilesPlugin(private val activity: Activity) : Plugin(activity) {
  private val pending = mutableListOf<Uri>()

  override fun load(webView: WebView) {
    collect(activity.intent)
  }

  override fun onNewIntent(intent: Intent) {
    collect(intent)
  }

  /** Remember the files another app sent us ("Share" or "Open with"). */
  private fun collect(intent: Intent?) {
    if (intent == null) return
    val uris = mutableListOf<Uri>()
    when (intent.action) {
      Intent.ACTION_SEND -> intent.streamExtra()?.let { uris.add(it) }
      Intent.ACTION_SEND_MULTIPLE -> uris.addAll(intent.streamListExtra())
      Intent.ACTION_VIEW -> intent.data?.let { uris.add(it) }
    }
    if (uris.isEmpty()) return
    synchronized(pending) { pending.addAll(uris) }
    // Don't import the same files again if the activity is recreated.
    intent.action = Intent.ACTION_MAIN
  }

  @Suppress("DEPRECATION")
  private fun Intent.streamExtra(): Uri? =
    if (Build.VERSION.SDK_INT >= 33) getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
    else getParcelableExtra(Intent.EXTRA_STREAM)

  @Suppress("DEPRECATION")
  private fun Intent.streamListExtra(): List<Uri> =
    (if (Build.VERSION.SDK_INT >= 33) getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
    else getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)) ?: emptyList()

  @Command
  fun takeIncoming(invoke: Invoke) {
    val args = invoke.parseArgs(IncomingArgs::class.java)
    val uris = synchronized(pending) { pending.toList().also { pending.clear() } }
    importInBackground(invoke, uris, File(args.destDir))
  }

  @Command
  fun pickFiles(invoke: Invoke) {
    // The Storage Access Framework picker also lists photos and, unlike the
    // photo picker, does not strip their location data.
    val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
      addCategory(Intent.CATEGORY_OPENABLE)
      type = "*/*"
      putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
    }
    startActivityForResult(invoke, intent, "pickResult")
  }

  @ActivityCallback
  fun pickResult(invoke: Invoke, result: ActivityResult) {
    val data = result.data
    if (result.resultCode != Activity.RESULT_OK || data == null) {
      invoke.resolve(JSObject().put("files", JSArray()))
      return
    }
    val uris = mutableListOf<Uri>()
    val clip = data.clipData
    if (clip != null) {
      for (i in 0 until clip.itemCount) uris.add(clip.getItemAt(i).uri)
    } else {
      data.data?.let { uris.add(it) }
    }
    val args = invoke.parseArgs(PickArgs::class.java)
    importInBackground(invoke, uris, File(args.destDir))
  }

  /** Copy the files in the background; one unreadable file doesn't stop the rest. */
  private fun importInBackground(invoke: Invoke, uris: List<Uri>, destDir: File) {
    Thread {
      val files = JSArray()
      var error: String? = null
      for (uri in uris) {
        try {
          val copied = importUri(uri, destDir) ?: continue
          files.put(JSObject().put("path", copied.absolutePath).put("name", copied.name))
        } catch (e: Exception) {
          error = e.message ?: e.toString()
        }
      }
      if (files.length() == 0 && error != null) {
        invoke.reject("Could not read the file: $error")
      } else {
        invoke.resolve(JSObject().put("files", files))
      }
    }.start()
  }

  /** Copy a content:// or file:// URI to `destDir/<n>/<original name>`. */
  private fun importUri(uri: Uri, destDir: File): File? {
    val name = sanitize(displayName(uri))
    var n = 1
    var dir: File
    do {
      dir = File(destDir, (n++).toString())
    } while (dir.exists())
    dir.mkdirs()
    val target = File(dir, name)
    val input = activity.contentResolver.openInputStream(uri) ?: return null
    input.use { src -> target.outputStream().use { dst -> src.copyTo(dst) } }
    return target
  }

  private fun displayName(uri: Uri): String? {
    if (uri.scheme == "content") {
      try {
        activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
          if (c.moveToFirst() && !c.isNull(0)) return c.getString(0)
        }
      } catch (_: Exception) {}
    }
    return uri.lastPathSegment?.substringAfterLast('/')
  }

  private fun sanitize(name: String?): String {
    val clean = (name ?: "").replace(Regex("[/\\\\\\u0000]"), "_").trim().trimStart('.')
    return clean.ifEmpty { "file" }
  }

  @Command
  fun saveFile(invoke: Invoke) {
    val args = invoke.parseArgs(SaveArgs::class.java)
    val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
      addCategory(Intent.CATEGORY_OPENABLE)
      type = args.mimeType
      putExtra(Intent.EXTRA_TITLE, args.name)
    }
    startActivityForResult(invoke, intent, "saveResult")
  }

  @ActivityCallback
  fun saveResult(invoke: Invoke, result: ActivityResult) {
    val uri = result.data?.data
    if (result.resultCode != Activity.RESULT_OK || uri == null) {
      invoke.resolve(JSObject().put("saved", false))
      return
    }
    val args = invoke.parseArgs(SaveArgs::class.java)
    Thread {
      try {
        val out = activity.contentResolver.openOutputStream(uri, "wt")
          ?: throw IllegalStateException("the location cannot be written")
        out.use { dst -> File(args.path).inputStream().use { src -> src.copyTo(dst) } }
        invoke.resolve(JSObject().put("saved", true))
      } catch (e: Exception) {
        invoke.reject("Could not save the file: ${e.message}")
      }
    }.start()
  }

  @Command
  fun shareFiles(invoke: Invoke) {
    val args = invoke.parseArgs(ShareArgs::class.java)
    try {
      val authority = "${activity.packageName}.mobilefiles"
      val uris = ArrayList(args.paths.map { FileProvider.getUriForFile(activity, authority, File(it)) })
      if (uris.isEmpty()) {
        invoke.resolve()
        return
      }
      val send = if (uris.size == 1) {
        Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, uris[0])
      } else {
        Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
      }
      send.type = args.mimeType
      // ClipData makes the read grant reach the app the user picks.
      val clip = ClipData.newRawUri(null, uris[0])
      for (u in uris.drop(1)) clip.addItem(ClipData.Item(u))
      send.clipData = clip
      send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      val chooser = Intent.createChooser(send, null)
      // Sending a cleaned file back to MetaScrub itself is never useful.
      chooser.putExtra(Intent.EXTRA_EXCLUDE_COMPONENTS, arrayOf(activity.componentName))
      activity.startActivity(chooser)
      invoke.resolve()
    } catch (e: Exception) {
      invoke.reject("Could not share the file: ${e.message}")
    }
  }
}
