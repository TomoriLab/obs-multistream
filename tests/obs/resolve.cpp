#include <QCoreApplication>
#include <QByteArray>
#include <QtGlobal>
#include <array>
#include <cassert>
#include <cstring>
#include <future>
extern "C" int oms_resolve(const char *, const void *, bool (*)(const void *), char *, size_t) noexcept;

static bool cancelled(const void *flag) { return *static_cast<const bool *>(flag); }

int main(int argc, char **argv)
{
    QCoreApplication app(argc,argv);
    auto worker=std::async(std::launch::async,[] {
        bool stop=true;
        std::array<char,512> out{};
        assert(oms_resolve("localhost",&stop,cancelled,out.data(),out.size())<0);
        assert(!out.front());
        stop=false;
        assert(oms_resolve("localhost",&stop,cancelled,out.data(),out.size())>0);
        assert(std::strstr(out.data(),"127.0.0.1") || std::strstr(out.data(),"::1"));
        assert(oms_resolve("localhost",&stop,cancelled,out.data(),1)<0);
    });
    while(worker.wait_for(std::chrono::milliseconds(10))!=std::future_status::ready)
        app.processEvents();
    worker.get();
}
