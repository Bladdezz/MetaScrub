package io.github.bladdezz.metascrub.mobilefiles

import androidx.core.content.FileProvider

/**
 * Serves cleaned copies to the app the user shares them with. A subclass so
 * it can sit next to the app's own FileProvider in the merged manifest.
 */
class MobileFilesProvider : FileProvider()
