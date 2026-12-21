#import <ApplicationServices/ApplicationServices.h>
#import <Foundation/Foundation.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <dispatch/dispatch.h>
#import <stdint.h>
#import <stdbool.h>
#import <stdlib.h>

typedef void (*FrameResult)(void *, const uint8_t *, size_t, uint32_t, uint32_t);

bool bp_editor_capture_available(void) {
    if (@available(macOS 14.0, *)) {
        return CGPreflightScreenCaptureAccess() && AXIsProcessTrusted();
    }
    return false;
}

// A frame belongs to a single SCWindow in the requested process. SCK composites that
// window even when an unrelated window covers it. Never capture a display on fallback.
bool bp_editor_capture(uint32_t pid, uint32_t window, void *context, FrameResult result) {
    if (!bp_editor_capture_available()) { return false; }
    if (@available(macOS 14.0, *)) {
        @autoreleasepool {
            dispatch_semaphore_t complete = dispatch_semaphore_create(0);
            __block CGImageRef frame = NULL;
            __block bool timed_out = false;
            NSObject *lock = [NSObject new];

            [SCShareableContent getShareableContentExcludingDesktopWindows:YES
                                                       onScreenWindowsOnly:YES
                                                        completionHandler:^(SCShareableContent *content, NSError *error) {
                if (content == nil || error != nil) { dispatch_semaphore_signal(complete); return; }
                SCWindow *chosen = nil;
                for (SCWindow *candidate in content.windows) {
                    pid_t owner = candidate.owningApplication.processID;
                    if (candidate.windowID == window && owner > 0 && (uint32_t)owner == pid) {
                        chosen = candidate;
                        break;
                    }
                }
                if (chosen == nil) { dispatch_semaphore_signal(complete); return; }
                SCContentFilter *filter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:chosen];
                SCStreamConfiguration *config = [SCStreamConfiguration new];
                config.showsCursor = NO;
                config.ignoreShadowsSingleWindow = YES;
                double width = chosen.frame.size.width, height = chosen.frame.size.height;
                if (width < 1 || height < 1) { dispatch_semaphore_signal(complete); return; }
                double scale = MIN(2.0, MIN(2560.0 / width, 1600.0 / height));
                config.width = (size_t)(width * scale);
                config.height = (size_t)(height * scale);
                if (config.width < 1 || config.height < 1) { dispatch_semaphore_signal(complete); return; }
                [SCScreenshotManager captureImageWithFilter:filter configuration:config completionHandler:^(CGImageRef image, NSError *captureError) {
                    @synchronized(lock) {
                        if (!timed_out && captureError == nil && image != NULL) {
                            frame = CGImageRetain(image);
                        }
                    }
                    dispatch_semaphore_signal(complete);
                }];
            }];

            long wait = dispatch_semaphore_wait(complete, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC));
            CGImageRef ready;
            @synchronized(lock) {
                timed_out = true;
                ready = frame;
                frame = NULL;
            }
            if (wait != 0 || ready == NULL) {
                if (ready != NULL) { CGImageRelease(ready); }
                return false;
            }

            size_t width = CGImageGetWidth(ready), height = CGImageGetHeight(ready);
            if (!width || !height || width > 2560 || height > 1600) {
                CGImageRelease(ready);
                return false;
            }
            size_t row = width * 4;
            uint8_t *rgba = calloc(height, row);
            CGColorSpaceRef color = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            CGContextRef ctx = rgba && color ? CGBitmapContextCreate(rgba, width, height, 8, row, color,
                    kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big) : NULL;
            if (ctx) {
                CGContextDrawImage(ctx, CGRectMake(0, 0, width, height), ready);
                result(context, rgba, row * height, (uint32_t)width, (uint32_t)height);
                CGContextRelease(ctx);
            }
            if (color) { CGColorSpaceRelease(color); }
            free(rgba);
            CGImageRelease(ready);
            return ctx != NULL;
        }
    }
    return false;
}
