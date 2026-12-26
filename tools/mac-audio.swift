// Reads and sets the volume of one sound device on a Mac, in decibels.
//
//   swift tools/mac-audio.swift                     list the devices
//   swift tools/mac-audio.swift "USB Audio"         show that device's levels
//   swift tools/mac-audio.swift "USB Audio" --out -6      set its output to -6 dB
//   swift tools/mac-audio.swift "USB Audio" --in 0        set its input to 0 dB
//   swift tools/mac-audio.swift "USB Audio" --out +5 --relative   5 dB up from where it is
//
// The volume keys and the Sound settings act on whichever output is selected,
// which is usually the speakers. A radio interface is a different device, and
// its level is what decides how hard the transmitter is driven. This sets that
// level by name, to a number, so that it is the same every time.
//
// The name may be any part of the device's name, in any case. Setting a level
// also takes the device off mute.

import CoreAudio
import Foundation

func fail(_ why: String) -> Never {
    FileHandle.standardError.write((why + "\n").data(using: .utf8)!)
    exit(1)
}

func address(_ selector: AudioObjectPropertySelector, _ scope: AudioObjectPropertyScope, _ element: UInt32 = 0) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress(mSelector: selector, mScope: scope, mElement: element)
}

func allDevices() -> [AudioDeviceID] {
    var a = address(kAudioHardwarePropertyDevices, kAudioObjectPropertyScopeGlobal)
    var size: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(AudioObjectID(kAudioObjectSystemObject), &a, 0, nil, &size) == noErr else { return [] }
    var ids = [AudioDeviceID](repeating: 0, count: Int(size) / MemoryLayout<AudioDeviceID>.size)
    guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &a, 0, nil, &size, &ids) == noErr else { return [] }
    return ids
}

func name(of id: AudioDeviceID) -> String {
    var a = address(kAudioObjectPropertyName, kAudioObjectPropertyScopeGlobal)
    var value: Unmanaged<CFString>?
    var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
    guard AudioObjectGetPropertyData(id, &a, 0, nil, &size, &value) == noErr, let v = value else { return "" }
    return v.takeRetainedValue() as String
}

/// How many channels the device has in this direction.
func channels(_ id: AudioDeviceID, _ scope: AudioObjectPropertyScope) -> Int {
    var a = address(kAudioDevicePropertyStreamConfiguration, scope)
    var size: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(id, &a, 0, nil, &size) == noErr, size > 0 else { return 0 }
    let raw = UnsafeMutableRawPointer.allocate(byteCount: Int(size), alignment: MemoryLayout<AudioBufferList>.alignment)
    defer { raw.deallocate() }
    guard AudioObjectGetPropertyData(id, &a, 0, nil, &size, raw) == noErr else { return 0 }
    let list = UnsafeMutableAudioBufferListPointer(raw.assumingMemoryBound(to: AudioBufferList.self))
    return list.reduce(0) { $0 + Int($1.mNumberChannels) }
}

/// The elements that carry a volume in this direction: the master, numbered
/// 0, if the device has one, and otherwise each channel, numbered from 1.
func volumeElements(_ id: AudioDeviceID, _ scope: AudioObjectPropertyScope) -> [UInt32] {
    var master = address(kAudioDevicePropertyVolumeDecibels, scope, 0)
    if AudioObjectHasProperty(id, &master) { return [0] }
    return (1...UInt32(max(1, channels(id, scope)))).filter {
        var a = address(kAudioDevicePropertyVolumeDecibels, scope, $0)
        return AudioObjectHasProperty(id, &a)
    }
}

func getFloat(_ id: AudioDeviceID, _ selector: AudioObjectPropertySelector, _ scope: AudioObjectPropertyScope, _ element: UInt32) -> Float32? {
    var a = address(selector, scope, element)
    var v: Float32 = 0
    var size = UInt32(MemoryLayout<Float32>.size)
    return AudioObjectGetPropertyData(id, &a, 0, nil, &size, &v) == noErr ? v : nil
}

func range(_ id: AudioDeviceID, _ scope: AudioObjectPropertyScope, _ element: UInt32) -> AudioValueRange? {
    var a = address(kAudioDevicePropertyVolumeRangeDecibels, scope, element)
    var v = AudioValueRange()
    var size = UInt32(MemoryLayout<AudioValueRange>.size)
    return AudioObjectGetPropertyData(id, &a, 0, nil, &size, &v) == noErr ? v : nil
}

func muted(_ id: AudioDeviceID, _ scope: AudioObjectPropertyScope) -> Bool? {
    var a = address(kAudioDevicePropertyMute, scope, 0)
    guard AudioObjectHasProperty(id, &a) else { return nil }
    var v: UInt32 = 0
    var size = UInt32(MemoryLayout<UInt32>.size)
    return AudioObjectGetPropertyData(id, &a, 0, nil, &size, &v) == noErr ? v != 0 : nil
}

func unmute(_ id: AudioDeviceID, _ scope: AudioObjectPropertyScope) {
    var a = address(kAudioDevicePropertyMute, scope, 0)
    guard AudioObjectHasProperty(id, &a) else { return }
    var v: UInt32 = 0
    _ = AudioObjectSetPropertyData(id, &a, 0, nil, UInt32(MemoryLayout<UInt32>.size), &v)
}

func describe(_ id: AudioDeviceID, _ scope: AudioObjectPropertyScope, _ word: String) {
    guard channels(id, scope) > 0 else { return }
    let elements = volumeElements(id, scope)
    if elements.isEmpty {
        print("  \(word): no volume that can be set")
        return
    }
    for e in elements {
        let db = getFloat(id, kAudioDevicePropertyVolumeDecibels, scope, e)
        let r = range(id, scope, e)
        let which = e == 0 ? "" : " channel \(e)"
        let now = db.map { String(format: "%+.1f dB", $0) } ?? "?"
        let span = r.map { String(format: "%+.1f to %+.1f dB", $0.mMinimum, $0.mMaximum) } ?? "range unknown"
        let mute = muted(id, scope) == true ? ", MUTED" : ""
        print("  \(word)\(which): \(now)  (can be \(span))\(mute)")
    }
}

func set(_ id: AudioDeviceID, _ scope: AudioObjectPropertyScope, _ word: String, to wanted: Float32, relative: Bool) {
    let elements = volumeElements(id, scope)
    if elements.isEmpty { fail("\(name(of: id)) has no \(word) volume that can be set.") }
    for e in elements {
        var a = address(kAudioDevicePropertyVolumeDecibels, scope, e)
        var settable: DarwinBoolean = false
        guard AudioObjectIsPropertySettable(id, &a, &settable) == noErr, settable.boolValue else {
            fail("\(name(of: id)) does not let its \(word) volume be set.")
        }
        var target = wanted
        if relative {
            guard let now = getFloat(id, kAudioDevicePropertyVolumeDecibels, scope, e) else { fail("Cannot read the \(word) volume.") }
            target = now + wanted
        }
        if let r = range(id, scope, e) {
            if target > Float32(r.mMaximum) {
                print(String(format: "  %+.1f dB is above this device's most, %+.1f dB: set to that", target, r.mMaximum))
                target = Float32(r.mMaximum)
            }
            if target < Float32(r.mMinimum) {
                print(String(format: "  %+.1f dB is below this device's least, %+.1f dB: set to that", target, r.mMinimum))
                target = Float32(r.mMinimum)
            }
        }
        let err = AudioObjectSetPropertyData(id, &a, 0, nil, UInt32(MemoryLayout<Float32>.size), &target)
        if err != noErr { fail("Setting the \(word) volume failed (error \(err)).") }
    }
    unmute(id, scope)
}

var args = Array(CommandLine.arguments.dropFirst())
if args.isEmpty {
    for id in allDevices() {
        let (o, i) = (channels(id, kAudioDevicePropertyScopeOutput), channels(id, kAudioDevicePropertyScopeInput))
        print("\(name(of: id))   (\(o) out, \(i) in)")
    }
    exit(0)
}
let wantedName = args.removeFirst().lowercased()
let matches = allDevices().filter { name(of: $0).lowercased().contains(wantedName) }
if matches.isEmpty { fail("No sound device has \"\(wantedName)\" in its name. Run this with no arguments for the list.") }
let names = Set(matches.map { name(of: $0) })
if names.count > 1 { fail("\"\(wantedName)\" fits more than one device: \(names.sorted().joined(separator: ", ")). Give more of the name.") }

let relative = args.contains("--relative")
args.removeAll { $0 == "--relative" }
var k = 0
while k < args.count {
    guard k + 1 < args.count, let db = Float32(args[k + 1]) else { fail("Usage: mac-audio.swift NAME [--out DB] [--in DB] [--relative]") }
    let scope: AudioObjectPropertyScope
    let word: String
    switch args[k] {
    case "--out":
        scope = kAudioDevicePropertyScopeOutput
        word = "output"
    case "--in":
        scope = kAudioDevicePropertyScopeInput
        word = "input"
    default:
        fail("Usage: mac-audio.swift NAME [--out DB] [--in DB] [--relative]")
    }
    // A device with both directions can appear once or as two entries.
    guard let id = matches.first(where: { channels($0, scope) > 0 }) else { fail("\(names.first!) has no \(word).") }
    set(id, scope, word, to: db, relative: relative)
    k += 2
}
for id in matches {
    print(name(of: id))
    describe(id, kAudioDevicePropertyScopeOutput, "output")
    describe(id, kAudioDevicePropertyScopeInput, "input")
}
