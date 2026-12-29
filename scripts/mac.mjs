// 把编好的程序装进 Jupen.app，再压成 zip。只能在 Mac 上跑：图标、签名和压缩都用系统自带的工具。
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { ROOT, VERSION, run } from './build.mjs'

const info = ({ build, id = 'app.jupen', name = 'Jupen 朱批', version = VERSION }) => `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>${id}</string>
  <key>CFBundleName</key><string>Jupen</string>
  <key>CFBundleDisplayName</key><string>${name}</string>
  <key>CFBundleExecutable</key><string>jupen</string>
  <key>CFBundleIconFile</key><string>jupen</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleVersion</key><string>${build}</string>
  <key>CFBundleDevelopmentRegion</key><string>zh_CN</string>
  <key>LSMinimumSystemVersion</key><string>15.0</string>
  <key>LSUIElement</key><true/>
  <key>NSServices</key><array><dict>
    <key>NSMenuItem</key><dict><key>default</key><string>Jupen: write or read this</string></dict>
    <key>NSMessage</key><string>improve</string>
    <key>NSPortName</key><string>Jupen</string>
    <key>NSSendTypes</key><array><string>NSStringPboardType</string><string>public.utf8-plain-text</string></array>
  </dict></array>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>按住快捷键说话时，朱批才录音，松手就停。</string>
  <key>NSSpeechRecognitionUsageDescription</key><string>接的 AI 服务不会听写时，朱批用 Mac 自带的听写听你说话。</string>
</dict></plist>
`

/** 没有苹果的开发者证书时，签名只写“-”：能运行，但每一版在系统眼里都是另一个软件。发布前再用 sign.mjs 签上固定的名字。 */
export function bundle({ program, ...about }, zip, identity = process.env.JUPEN_APPLE_IDENTITY || '-') {
  const tmp = mkdtempSync(join(tmpdir(), 'jupen-app-')), app = join(tmp, 'Jupen.app'), inside = join(app, 'Contents')
  try {
    mkdirSync(join(inside, 'MacOS'), { recursive: true })
    mkdirSync(join(inside, 'Resources'))
    writeFileSync(join(inside, 'Info.plist'), info(about))
    copyFileSync(program, join(inside, 'MacOS', 'jupen'))
    const icons = join(tmp, 'jupen.iconset')
    mkdirSync(icons)
    for (const size of [16, 32, 128, 256, 512])
      for (const scale of [1, 2])
        run('sips', ['-z', `${size * scale}`, `${size * scale}`, join(ROOT, 'scripts', 'icon', 'mac.png'), '--out', join(icons, `icon_${size}x${size}${scale > 1 ? '@2x' : ''}.png`)], { stdio: 'ignore' })
    run('iconutil', ['-c', 'icns', icons, '-o', join(inside, 'Resources', 'jupen.icns')])
    run('plutil', ['-lint', join(inside, 'Info.plist')])
    run('codesign', ['--force', '--sign', identity, app])
    run('codesign', ['--verify', '--strict', app])
    run('ditto', ['-c', '-k', '--keepParent', app, zip])
  } finally {
    rmSync(tmp, { recursive: true, force: true })
  }
}
