package ee.felrax.android

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import android.util.Log
import androidx.documentfile.provider.DocumentFile
import androidx.core.net.toUri
import java.io.File
import org.json.JSONArray
import org.json.JSONObject

private const val REQUEST_OPEN_TILE_FILE = 1
private const val REQUEST_OPEN_TILE_DIRECTORY = 2
private const val EXTRA_MODE = "ee.felrax.android.local_tiles.MODE"
private const val EXTRA_EXTENSIONS = "ee.felrax.android.local_tiles.EXTENSIONS"
private const val EXTRA_MAP_SOURCE_IMPORT = "ee.felrax.android.local_tiles.MAP_SOURCE_IMPORT"
private const val MODE_FILE = "file"
private const val MODE_DIRECTORY = "directory"

object FelraxLocalTilePicker {
    private const val TAG = "FelraxLocalTilePicker"

    @Volatile
    private var selectionResult: String? = null

    @Volatile
    private var mapSourceResult: String? = null

    @JvmStatic
    fun openMaps(context: Context) {
        launch(context, MODE_FILE, "xml,zip,json", true)
    }

    @JvmStatic
    fun pollMapSourceResult(): String? = synchronized(this) {
        mapSourceResult.also { mapSourceResult = null }
    }

    internal fun completeMapSource(result: String) = synchronized(this) {
        mapSourceResult = result
    }

    @JvmStatic
    fun openFile(context: Context, extensionsCsv: String) {
        launch(context, MODE_FILE, extensionsCsv)
    }

    @JvmStatic
    fun openDirectory(context: Context) {
        launch(context, MODE_DIRECTORY, "")
    }

    @JvmStatic
    fun pollResult(): String? = synchronized(this) {
        selectionResult.also { selectionResult = null }
    }

    @JvmStatic
    fun readXyzTile(context: Context, treeUri: String, z: Int, x: Int, y: Int): ByteArray? {
        return try {
            val root = DocumentFile.fromTreeUri(context, treeUri.toUri()) ?: return null
            val zDir = root.findFile(z.toString())?.takeIf { it.isDirectory } ?: return null
            val xDir = zDir.findFile(x.toString())?.takeIf { it.isDirectory } ?: return null
            for (extension in arrayOf("png", "jpg", "jpeg", "webp", "pbf", "mvt", "avif")) {
                val tile = xDir.findFile("$y.$extension") ?: continue
                return context.contentResolver.openInputStream(tile.uri)?.use { it.readBytes() }
            }
            null
        } catch (error: Throwable) {
            Log.e(TAG, "Unable to read XYZ tile z=$z x=$x y=$y", error)
            null
        }
    }

    @JvmStatic
    fun readXyzTileMetadata(context: Context, treeUri: String): String? {
        return try {
            val root = DocumentFile.fromTreeUri(context, treeUri.toUri()) ?: return null
            val metadataFile = root.findFile("metadata.json")
            val metadata = metadataFile?.let { file ->
                context.contentResolver.openInputStream(file.uri)?.bufferedReader()?.use { reader ->
                    val value = reader.readText()
                    require(value.length <= 1_048_576) { "Tile metadata exceeds 1 MiB." }
                    JSONObject(value)
                }
            } ?: JSONObject()
            val zoomLevels = root.listFiles().filter { it.isDirectory }.mapNotNull { it.name?.toIntOrNull() }
                .filter { it in 0..30 }
                .distinct()
                .sorted()
            val zooms = JSONArray().apply { zoomLevels.forEach { put(it) } }
            val maximumZoom = zoomLevels.maxOrNull()
            val coverage = maximumZoom?.let { zoom ->
                var minX = Int.MAX_VALUE
                var maxX = Int.MIN_VALUE
                var minY = Int.MAX_VALUE
                var maxY = Int.MIN_VALUE
                val zoomDirectory = root.findFile(zoom.toString())
                zoomDirectory?.listFiles()?.filter { it.isDirectory }?.forEach xLoop@{ xDirectory ->
                    val x = xDirectory.name?.toIntOrNull() ?: return@xLoop
                    xDirectory.listFiles().forEach tileLoop@{ tile ->
                        val row = tile.name?.substringBeforeLast('.', "")?.toIntOrNull()
                            ?: return@tileLoop
                        minX = minOf(minX, x)
                        maxX = maxOf(maxX, x)
                        minY = minOf(minY, row)
                        maxY = maxOf(maxY, row)
                    }
                }
                if (minX == Int.MAX_VALUE) {
                    null
                } else {
                    JSONObject()
                        .put("zoom", zoom)
                        .put("minX", minX)
                        .put("maxX", maxX)
                        .put("minY", minY)
                        .put("maxY", maxY)
                }
            }
            JSONObject()
                .put("metadata", metadata)
                .put("zooms", zooms)
                .put("coverage", coverage)
                .toString()
        } catch (error: Throwable) {
            Log.e(TAG, "Unable to read XYZ tile metadata", error)
            null
        }
    }

    private fun launch(context: Context, mode: String, extensionsCsv: String, mapImport: Boolean = false) {
        synchronized(this) { if (mapImport) mapSourceResult = null else selectionResult = null }
        try {
            context.startActivity(
                Intent(context, FelraxLocalTilePickerActivity::class.java)
                    .putExtra(EXTRA_MAP_SOURCE_IMPORT, mapImport)
                    .putExtra(EXTRA_MODE, mode)
                    .putExtra(EXTRA_EXTENSIONS, extensionsCsv)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
        } catch (error: Throwable) {
            Log.e(TAG, "Unable to open local tile selection", error)
            val result = "error:${error.message ?: "Unable to open local tile selection."}"
            if (mapImport) completeMapSource(result) else complete(result)
        }
    }

    internal fun complete(result: String) = synchronized(this) {
        selectionResult = result
    }
}

class FelraxLocalTilePickerActivity : Activity() {
    private var mapSourceImport = false
    private var mode: String = MODE_FILE
    private var extensions: Set<String> = emptySet()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        mapSourceImport = intent.getBooleanExtra(EXTRA_MAP_SOURCE_IMPORT, false)
        mode = intent.getStringExtra(EXTRA_MODE) ?: MODE_FILE
        extensions = intent.getStringExtra(EXTRA_EXTENSIONS)
            .orEmpty()
            .split(',')
            .map { it.trim().lowercase() }
            .filter { it.isNotEmpty() }
            .toSet()
        try {
            val pickerIntent = if (mode == MODE_DIRECTORY) {
                Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).addFlags(
                    Intent.FLAG_GRANT_READ_URI_PERMISSION or
                        Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION,
                )
            } else {
                Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = if (mapSourceImport) "*/*" else "application/octet-stream"
                    putExtra(
                        Intent.EXTRA_MIME_TYPES,
                        if (mapSourceImport) arrayOf("application/xml", "text/xml", "application/json", "application/zip", "application/x-zip-compressed", "application/octet-stream")
                        else arrayOf("application/octet-stream", "application/vnd.sqlite3", "application/vnd.pmtiles"),
                    )
                }
            }
            startActivityForResult(
                pickerIntent,
                if (mode == MODE_DIRECTORY) REQUEST_OPEN_TILE_DIRECTORY else REQUEST_OPEN_TILE_FILE,
            )
        } catch (error: Throwable) {
            fail("Unable to open local tile selection.", error)
        }
    }

    @Deprecated("Uses the platform activity-result callback for document providers")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQUEST_OPEN_TILE_DIRECTORY) {
            finishDirectory(resultCode, data?.data)
        } else if (requestCode == REQUEST_OPEN_TILE_FILE) {
            finishFile(resultCode, data?.data)
        }
    }

    private fun finishDirectory(resultCode: Int, uri: Uri?) {
        if (resultCode != RESULT_OK || uri == null) {
            completeResult("cancelled")
            finish()
            return
        }
        try {
            contentResolver.takePersistableUriPermission(
                uri,
                Intent.FLAG_GRANT_READ_URI_PERMISSION,
            )
            completeResult(uri.toString())
            finish()
        } catch (error: Throwable) {
            fail("Unable to retain access to the tile directory.", error)
        }
    }

    private fun finishFile(resultCode: Int, uri: Uri?) {
        if (resultCode != RESULT_OK || uri == null) {
            completeResult("cancelled")
            finish()
            return
        }
        try {
            val displayName = contentResolver.query(
                uri,
                arrayOf(OpenableColumns.DISPLAY_NAME),
                null,
                null,
                null,
            )?.use { cursor ->
                if (cursor.moveToFirst()) cursor.getString(0) else null
            } ?: "offline-tiles"
            val extension = displayName.substringAfterLast('.', "").lowercase()
            if (extension !in extensions) {
                error("Select a ${extensions.joinToString(" or .", prefix = ".")} file.")
            }
            val safeName = displayName.replace(Regex("[^A-Za-z0-9._-]"), "_")
            if (mapSourceImport) {
                Thread {
                    var destination: File? = null
                    try {
                        val directory = File(cacheDir, "map_source_imports").apply { mkdirs() }
                        val importedFile = File(directory, "${System.currentTimeMillis()}-$safeName")
                        destination = importedFile
                        contentResolver.openInputStream(uri)?.use { input ->
                            importedFile.outputStream().use { output ->
                                val buffer = ByteArray(65536)
                                var total = 0L
                                while (true) {
                                    val count = input.read(buffer)
                                    if (count < 0) break
                                    total += count
                                    if (total > 16L * 1024L * 1024L) error("Map source import exceeds 16 MB.")
                                    output.write(buffer, 0, count)
                                }
                            }
                        } ?: error("Unable to read the selected map source.")
                        runOnUiThread { completeResult(importedFile.absolutePath); finish() }
                    } catch (error: Throwable) {
                        destination?.delete()
                        runOnUiThread { fail(error.message ?: "Unable to import the selected map source.", error) }
                    }
                }.start()
                return
            }
            val directory = File(filesDir, "local_tiles").apply { mkdirs() }
            val destination = File(directory, "${System.currentTimeMillis()}-$safeName")
            contentResolver.openInputStream(uri)?.use { input ->
                destination.outputStream().use { output -> input.copyTo(output) }
            } ?: error("Unable to read the selected tile archive.")
            completeResult(destination.absolutePath)
            finish()
        } catch (error: Throwable) {
            fail(error.message ?: "Unable to import the selected tile archive.", error)
        }
    }

    private fun completeResult(result: String) {
        if (mapSourceImport) FelraxLocalTilePicker.completeMapSource(result)
        else FelraxLocalTilePicker.complete(result)
    }

    private fun fail(message: String, error: Throwable? = null) {
        if (error == null) {
            Log.e(TAG, message)
        } else {
            Log.e(TAG, message, error)
        }
        completeResult("error:$message")
        finish()
    }

    private companion object {
        const val TAG = "FelraxLocalTilePicker"
    }
}
