// A display surface only. There is no origin, message handler or bridge back
// to the queue. GPUI handles clipping, keyboard focus and the view's lifetime.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

@interface SKDesignView : WKWebView <WKNavigationDelegate, WKUIDelegate>
@end

@implementation SKDesignView
- (void)webView:(WKWebView *)view
        decidePolicyForNavigationAction:(WKNavigationAction *)action
        decisionHandler:(void (^)(WKNavigationActionPolicy))decide {
    NSString *url = action.request.URL.absoluteString;
    BOOL local = action.targetFrame.isMainFrame &&
        ([url isEqualToString:@"about:blank"] || [url hasPrefix:@"about:blank#"]);
    decide(local ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}

- (void)webView:(WKWebView *)view
        runOpenPanelWithParameters:(WKOpenPanelParameters *)parameters
        initiatedByFrame:(WKFrameInfo *)frame
        completionHandler:(void (^)(NSArray<NSURL *> *))complete {
    complete(nil);
}

- (NSMenu *)menuForEvent:(NSEvent *)event { return nil; }
- (BOOL)performDragOperation:(id<NSDraggingInfo>)sender { return NO; }

- (void)webViewWebContentProcessDidTerminate:(WKWebView *)view {
    [view loadHTMLString:@"<p>This preview stopped. Reopen the task to try again.</p>"
                 baseURL:nil];
}
@end

void *sk_design_view(const unsigned char *bytes, size_t length) {
    if (![NSThread isMainThread]) return NULL;
    NSString *html = [[NSString alloc] initWithBytes:bytes length:length
                                            encoding:NSUTF8StringEncoding];
    if (!html) return NULL;
    WKWebViewConfiguration *config = [WKWebViewConfiguration new];
    config.websiteDataStore = [WKWebsiteDataStore nonPersistentDataStore];
    config.defaultWebpagePreferences.allowsContentJavaScript = NO;
    config.preferences.javaScriptCanOpenWindowsAutomatically = NO;
    config.allowsAirPlayForMediaPlayback = NO;
    config.mediaTypesRequiringUserActionForPlayback = WKAudiovisualMediaTypeAll;
    SKDesignView *web = [[SKDesignView alloc] initWithFrame:NSMakeRect(0, 0, 720, 360)
                                             configuration:config];
    web.navigationDelegate = web;
    web.UIDelegate = web;
    web.allowsLinkPreview = NO;
    web.allowsMagnification = YES;
    [web setAccessibilityLabel:@"Design preview"];
    [web loadHTMLString:html baseURL:nil];
    return (__bridge_retained void *)web;
}

void sk_release_design_view(void *view) {
    (void)CFBridgingRelease(view);
}
