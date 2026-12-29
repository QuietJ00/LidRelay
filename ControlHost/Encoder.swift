import VideoToolbox
import Foundation

final class Encoder {
    let channel:Channel
    private var session:VTCompressionSession?
    private let gate = DispatchSemaphore(value:6)
    private var count:Int64 = 0
    func ack() { gate.signal() }
    init?(_ ch:Channel, width:Int,height:Int) {
        channel = ch
        #if DESKTOP_HOST
        let spec = [kVTVideoEncoderSpecification_EnableLowLatencyRateControl:true,kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder:true] as CFDictionary
        #else
        // Permit the software codec when no hardware acceleration is exposed.
        let spec: CFDictionary? = nil
        #endif
        guard VTCompressionSessionCreate(allocator:nil,width:Int32(width),height:Int32(height),codecType:kCMVideoCodecType_H264,
            encoderSpecification:spec,imageBufferAttributes:nil,compressedDataAllocator:nil,outputCallback:nil,
            refcon:nil,compressionSessionOut:&session) == noErr, let session else { return nil }
        let props:[CFString:Any] = [kVTCompressionPropertyKey_RealTime:true,kVTCompressionPropertyKey_MaxFrameDelayCount:1,
            kVTCompressionPropertyKey_AllowFrameReordering:false,kVTCompressionPropertyKey_MaxKeyFrameInterval:45,
            kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration:1,kVTCompressionPropertyKey_ExpectedFrameRate:45,
            kVTCompressionPropertyKey_AverageBitRate:9_000_000,
            kVTCompressionPropertyKey_ProfileLevel:kVTProfileLevel_H264_Main_AutoLevel]
        guard VTSessionSetProperties(session,propertyDictionary:props as CFDictionary) == noErr,
              VTCompressionSessionPrepareToEncodeFrames(session) == 0 else { return nil }
    }
    deinit { if let session { VTCompressionSessionInvalidate(session) } }
    // Do not feed stale frames into the codec behind a slow network.
    @discardableResult func push(_ pixel:CVPixelBuffer) -> Bool {
        guard let session, gate.wait(timeout:.now()) == .success else { return false }
        count += 1
        let time = CMTime(value:count,timescale:45)
        let code = VTCompressionSessionEncodeFrame(session,imageBuffer:pixel,presentationTimeStamp:time,
            duration:CMTime(value:1,timescale:45),frameProperties:nil,infoFlagsOut:nil) { [weak self] status,_,sample in
            guard let self else { return }
            guard status == 0, let sample, let format = sample.formatDescription, let block = sample.dataBuffer else {
                self.ack();return
            }
            var data = Data()
            for i in 0...1 {
                var ptr:UnsafePointer<UInt8>?,size = 0
                guard CMVideoFormatDescriptionGetH264ParameterSetAtIndex(format,parameterSetIndex:i,parameterSetPointerOut:&ptr,
                    parameterSetSizeOut:&size,parameterSetCountOut:nil,nalUnitHeaderLengthOut:nil) == 0,
                    let ptr, size < 65536 else { self.ack(); return }
                var len = UInt16(size).bigEndian
                withUnsafeBytes(of:&len) { data.append(contentsOf:$0) }
                data.append(ptr,count:size)
            }
            let start = data.count, size = CMBlockBufferGetDataLength(block)
            data.count += size
            let result = data.withUnsafeMutableBytes { buf in
                CMBlockBufferCopyDataBytes(block,atOffset:0,dataLength:size,destination:buf.baseAddress!.advanced(by:start))
            }
            guard result == 0 else { self.ack();return }
            self.channel.send(1,data)
        }
        if code != 0 { ack();return false }
        #if !DESKTOP_HOST
        VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp:time)
        #endif
        return true
    }
}
