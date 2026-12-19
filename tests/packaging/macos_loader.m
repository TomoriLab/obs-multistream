// Load the installed bundle using only the frameworks in the vendor's OBS.app.
// This process never initializes the OBS frontend, so it must not call obs_module_load.
#import <Foundation/Foundation.h>
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

int main(int argc, const char *argv[])
{
    @autoreleasepool {
        if (argc != 2)
            return 2;

        NSString *path = [NSString stringWithUTF8String:argv[1]];
        NSBundle *plugin = [NSBundle bundleWithPath:path];
        NSString *expected = [path stringByAppendingPathComponent:@"Contents/MacOS/obs-multistream"];
        if (![plugin.bundleIdentifier isEqualToString:@"dev.tomorilab.obs-multistream"] ||
            ![plugin.executablePath isEqualToString:expected] ||
            ![[plugin.resourcePath lastPathComponent] isEqualToString:@"Resources"]) {
            NSLog(@"Invalid OBS bundle metadata at %@", path);
            return 1;
        }

        NSError *error = nil;
        if (![plugin loadAndReturnError:&error]) {
            NSLog(@"The OBS framework loader rejected the plugin: %@", error);
            return 1;
        }
        void *handle = dlopen(plugin.executablePath.fileSystemRepresentation, RTLD_NOW | RTLD_LOCAL);
        if (!handle) {
            fprintf(stderr, "%s\n", dlerror());
            return 1;
        }
        uint32_t (*version)(void) = dlsym(handle, "obs_module_ver");
        const char *(*name)(void) = dlsym(handle, "obs_module_name");
        if (!version || !name || version() >> 24 != 33 || strcmp(name(), "OBS Multistream") ||
            !dlsym(handle, "obs_module_load") || !dlsym(handle, "obs_module_set_pointer") ||
            !dlsym(handle, "obs_module_description") || !dlsym(handle, "obs_module_unload")) {
            fputs("Unexpected module identity or ABI\n", stderr);
            return 1;
        }
        puts("NSBundle resolved the OBS 33 module and all required entry points.");
        dlclose(handle);
    }
    return 0;
}
