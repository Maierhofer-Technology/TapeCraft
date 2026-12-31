// winit owns the application delegate. Observe the launch notification so
// Finder can open a document both at launch and while a transfer is running.
#import <AppKit/AppKit.h>
#import <CoreServices/CoreServices.h>

@interface TapeCraftDocuments : NSObject
@end

@implementation TapeCraftDocuments
+ (void)load {
    @autoreleasepool {
        [NSNotificationCenter.defaultCenter addObserver:self
                                              selector:@selector(install:)
                                                  name:NSApplicationWillFinishLaunchingNotification
                                                object:nil];
    }
}

+ (void)install:(NSNotification *)notification {
    (void)notification;
    if (![NSBundle.mainBundle.bundleIdentifier isEqualToString:@"technology.maierhofer.tapecraft"]) return;
    [NSAppleEventManager.sharedAppleEventManager setEventHandler:self
                                                    andSelector:@selector(open:reply:)
                                                  forEventClass:kCoreEventClass
                                                     andEventID:kAEOpenDocuments];
}

+ (void)open:(NSAppleEventDescriptor *)event reply:(NSAppleEventDescriptor *)reply {
    (void)reply;
    NSAppleEventDescriptor *items = [event paramDescriptorForKeyword:keyDirectObject];
    if (items.numberOfItems != 1) { NSBeep(); return; }
    NSURL *url = [[items descriptorAtIndex:1] coerceToDescriptorType:typeFileURL].fileURLValue;
    if (!url.isFileURL || !url.path.isAbsolutePath ||
        ![url.pathExtension.lowercaseString isEqualToString:@"tapecraft"]) {
        NSBeep();
        return;
    }
    // Review in an independent window. The selection supplies one literal
    // path, never a command, device, destination or permission to start I/O.
    NSTask *review = [[NSTask alloc] init];
    review.executableURL = NSBundle.mainBundle.executableURL;
    review.arguments = @[@"--open-reference", url.path];
    NSError *error = nil;
    if (![review launchAndReturnError:&error]) [NSApp presentError:error];
}
@end
