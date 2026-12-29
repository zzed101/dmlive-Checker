// Render only our own client area. No screen recording permission needed.
#import <Cocoa/Cocoa.h>

int capture(const char *title, const char *path) {
    @autoreleasepool {
        for (NSWindow *window in NSApp.windows) {
            if (![window.title isEqualToString:@(title)] || !window.visible) continue;
            NSView *view = window.contentView;
            [view displayIfNeeded];
            NSBitmapImageRep *bitmap = [view bitmapImageRepForCachingDisplayInRect:view.bounds];
            [view cacheDisplayInRect:view.bounds toBitmapImageRep:bitmap];
            NSData *png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
            return [png writeToFile:@(path) atomically:YES];
        }
        return 0;
    }
}
