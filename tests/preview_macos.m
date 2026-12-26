// Run from a logged-in macOS session with scripts/verify-preview-macos.
// The headless GPUI renderer covers layout but cannot composite a WebKit process.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

extern void *sk_design_view(const unsigned char *, size_t);
extern void sk_release_design_view(void *);

static void waitFor(BOOL (^ready)(void)) {
    NSDate *until = [NSDate dateWithTimeIntervalSinceNow:12];
    while (!ready() && until.timeIntervalSinceNow > 0) {
        [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
    }
    NSCAssert(ready(), @"WebKit did not finish in time");
}

static id inspect(WKWebView *view, NSString *script) {
    // This privileged inspection code exists only in the test binary.
    __block BOOL done = NO;
    __block id result;
    [view evaluateJavaScript:script completionHandler:^(id value, NSError *error) {
        NSCAssert(!error, @"%@", error);
        result = value;
        done = YES;
    }];
    waitFor(^BOOL{ return done; });
    return result;
}

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        NSString *sample = @"<style>body{background:#f3ebd2}section{height:500px}</style>"
            "<h1>Compare layouts</h1><a href='#B'>Try B</a><details><summary>Preview</summary>Details</details>"
            "<section>A</section><section id='B'>B</section><script>document.title='unsafe'</script>";
        NSData *doc = [sample dataUsingEncoding:NSUTF8StringEncoding];
        void *raw = sk_design_view(doc.bytes, doc.length);
        WKWebView *view = (__bridge WKWebView *)raw;
        NSCAssert(view && !view.configuration.websiteDataStore.persistent, @"Missing private document");
        NSCAssert(!view.configuration.defaultWebpagePreferences.allowsContentJavaScript, @"Scripts enabled");
        NSWindow *window = [[NSWindow alloc] initWithContentRect:view.frame styleMask:NSWindowStyleMaskBorderless
                                                       backing:NSBackingStoreBuffered defer:NO];
        window.contentView = view;
        sk_release_design_view(raw);
        waitFor(^BOOL{ return !view.loading && view.estimatedProgress == 1; });
        NSCAssert([inspect(view, @"document.querySelector('h1').textContent") isEqual:@"Compare layouts"], @"Missing HTML");
        NSCAssert(![view.title isEqual:@"unsafe"], @"Page script ran");
        NSCAssert([inspect(view, @"document.querySelector('summary').click(); document.querySelector('details').open") boolValue], @"Details unavailable");
        __block BOOL captured = NO;
        [view takeSnapshotWithConfiguration:nil completionHandler:^(NSImage *image, NSError *error) {
            NSCAssert(image && !error && image.size.width > 0, @"No preview. %@", error);
            captured = YES;
        }];
        waitFor(^BOOL{ return captured; });
        inspect(view, @"document.querySelector('a').click()");
        waitFor(^BOOL{ return [view.URL.absoluteString isEqual:@"about:blank#B"]; });
        NSCAssert([inspect(view, @"window.scrollY > 0") boolValue], @"Fragment did not scroll");
        [view loadRequest:[NSURLRequest requestWithURL:[NSURL URLWithString:@"data:text/plain,unwanted"]]];
        waitFor(^BOOL{ return !view.loading; });
        NSCAssert([view.URL.scheme isEqual:@"about"], @"Unexpected navigation");
        puts("Verified WebKit rendering, private storage, script blocking, details, fragments and navigation policy.");
    }
}
