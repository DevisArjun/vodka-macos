// A standalone Windows smoke test. No game files or shader caches needed.
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <d3d12.h>
#include <dxgi1_2.h>
#include <stdio.h>
#include <string.h>

#define CHECK(call) do { \
    HRESULT hr = (call); \
    if (FAILED(hr)) { fprintf(stderr, "%s failed: 0x%08lx\n", #call, (unsigned long)hr); return 1; } \
} while (0)

// Exercise the translated queue and wait for GPU completion before mapping.
static int check_copy(ID3D12Device *device) {
    enum { size = 4096 };
    ID3D12CommandQueue *queue;
    ID3D12CommandAllocator *allocator;
    ID3D12GraphicsCommandList *list;
    ID3D12Fence *fence;
    ID3D12Resource *upload, *readback;
    D3D12_COMMAND_QUEUE_DESC desc = { .Type = D3D12_COMMAND_LIST_TYPE_DIRECT };
    CHECK(ID3D12Device_CreateCommandQueue(device, &desc, &IID_ID3D12CommandQueue, (void **)&queue));
    CHECK(ID3D12Device_CreateCommandAllocator(device, desc.Type, &IID_ID3D12CommandAllocator, (void **)&allocator));
    CHECK(ID3D12Device_CreateCommandList(device, 0, desc.Type, allocator, NULL,
                                        &IID_ID3D12GraphicsCommandList, (void **)&list));
    CHECK(ID3D12Device_CreateFence(device, 0, D3D12_FENCE_FLAG_NONE, &IID_ID3D12Fence, (void **)&fence));

    D3D12_RESOURCE_DESC buffer = {
        .Dimension = D3D12_RESOURCE_DIMENSION_BUFFER, .Width = size, .Height = 1,
        .DepthOrArraySize = 1, .MipLevels = 1, .SampleDesc.Count = 1, .Layout = D3D12_TEXTURE_LAYOUT_ROW_MAJOR
    };
    D3D12_HEAP_PROPERTIES heap = { .Type = D3D12_HEAP_TYPE_UPLOAD, .CreationNodeMask = 1, .VisibleNodeMask = 1 };
    CHECK(ID3D12Device_CreateCommittedResource(device, &heap, D3D12_HEAP_FLAG_NONE, &buffer,
        D3D12_RESOURCE_STATE_GENERIC_READ, NULL, &IID_ID3D12Resource, (void **)&upload));
    heap.Type = D3D12_HEAP_TYPE_READBACK;
    CHECK(ID3D12Device_CreateCommittedResource(device, &heap, D3D12_HEAP_FLAG_NONE, &buffer,
        D3D12_RESOURCE_STATE_COPY_DEST, NULL, &IID_ID3D12Resource, (void **)&readback));
    unsigned char expected[size];
    for (int i = 0; i < size; ++i) expected[i] = (unsigned char)(i ^ (i >> 8));
    // A nonzero seed for two ten-word budgets and a separate zero source.
    enum { words = 10, bytes = words * sizeof(UINT), result = size - 2 * bytes };
    memset(expected + 128, 0, bytes);
    void *mapped;
    D3D12_RANGE empty = {0, 0};
    CHECK(ID3D12Resource_Map(upload, 0, &empty, &mapped));
    memcpy(mapped, expected, size);
    ID3D12Resource_Unmap(upload, 0, NULL);
    ID3D12GraphicsCommandList_CopyBufferRegion(list, readback, 0, upload, 0, result);

    // A/B the indirect clamp reset. Some D3DMetal versions accept an
    // immediate write but leave the old counters in the device buffer.
    ID3D12GraphicsCommandList2 *list2;
    CHECK(ID3D12GraphicsCommandList_QueryInterface(list, &IID_ID3D12GraphicsCommandList2, (void **)&list2));
    ID3D12Resource *budget;
    heap.Type = D3D12_HEAP_TYPE_DEFAULT;
    buffer.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    CHECK(ID3D12Device_CreateCommittedResource(device, &heap, D3D12_HEAP_FLAG_NONE, &buffer,
        D3D12_RESOURCE_STATE_COPY_DEST, NULL, &IID_ID3D12Resource, (void **)&budget));
    ID3D12GraphicsCommandList_CopyBufferRegion(list, budget, 0, upload, 16, 2 * bytes);
    D3D12_RESOURCE_BARRIER barrier = {
        .Type = D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        .Transition = { .pResource = budget, .StateBefore = D3D12_RESOURCE_STATE_COPY_DEST,
                        .StateAfter = D3D12_RESOURCE_STATE_UNORDERED_ACCESS }
    };
    ID3D12GraphicsCommandList_ResourceBarrier(list, 1, &barrier);
    barrier.Transition.StateBefore = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    barrier.Transition.StateAfter = D3D12_RESOURCE_STATE_COPY_DEST;
    ID3D12GraphicsCommandList_ResourceBarrier(list, 1, &barrier);
    D3D12_WRITEBUFFERIMMEDIATE_PARAMETER writes[words];
    for (int i = 0; i < words; ++i) {
        writes[i].Dest = ID3D12Resource_GetGPUVirtualAddress(budget) + i * sizeof(UINT);
        writes[i].Value = 0;
    }
    ID3D12GraphicsCommandList2_WriteBufferImmediate(list2, words, writes, NULL);
    ID3D12GraphicsCommandList_CopyBufferRegion(list, budget, bytes, upload, 128, bytes);
    barrier.Transition.StateBefore = D3D12_RESOURCE_STATE_COPY_DEST;
    barrier.Transition.StateAfter = D3D12_RESOURCE_STATE_COPY_SOURCE;
    ID3D12GraphicsCommandList_ResourceBarrier(list, 1, &barrier);
    ID3D12GraphicsCommandList_CopyBufferRegion(list, readback, result, budget, 0, 2 * bytes);
    CHECK(ID3D12GraphicsCommandList_Close(list));
    ID3D12CommandList *commands = (ID3D12CommandList *)list;
    ID3D12CommandQueue_ExecuteCommandLists(queue, 1, &commands);
    CHECK(ID3D12CommandQueue_Signal(queue, fence, 1));
    ULONGLONG start = GetTickCount64();
    while (ID3D12Fence_GetCompletedValue(fence) == 0 && GetTickCount64() - start < 10000) Sleep(1);
    if (ID3D12Fence_GetCompletedValue(fence) != 1) {
        fprintf(stderr, "D3D12 fence timed out or device was removed\n");
        return 1;
    }
    CHECK(ID3D12Resource_Map(readback, 0, NULL, &mapped));
    const unsigned char *counters = (const unsigned char *)mapped + result;
    int immediate = memcmp(counters, expected + 128, bytes);
    int copied = memcmp(counters + bytes, expected + 128, bytes);
    printf("Indirect reset: WriteBufferImmediate=%s CopyBufferRegion=%s\n",
           immediate ? "failed" : "ok", copied ? "failed" : "ok");
    int mismatch = memcmp(mapped, expected, result) || copied;
    ID3D12GraphicsCommandList2_Release(list2);
    ID3D12Resource_Release(budget);
    ID3D12Resource_Unmap(readback, 0, &empty);
    ID3D12Resource_Release(readback);
    ID3D12Resource_Release(upload);
    ID3D12Fence_Release(fence);
    ID3D12GraphicsCommandList_Release(list);
    ID3D12CommandAllocator_Release(allocator);
    ID3D12CommandQueue_Release(queue);
    if (mismatch) {
        fprintf(stderr, "D3D12 readback mismatch\n");
        return 1;
    }
    puts("D3D12 copy, fence and readback passed");
    return 0;
}

int main(void) {
    puts("VODKA: Windows x64 probe running");
    fflush(stdout);
    IDXGIFactory1 *factory;
    IDXGIAdapter1 *adapter;
    DXGI_ADAPTER_DESC1 desc;
    ID3D12Device *device;
    CHECK(CreateDXGIFactory1(&IID_IDXGIFactory1, (void **)&factory));
    CHECK(IDXGIFactory1_EnumAdapters1(factory, 0, &adapter));
    CHECK(IDXGIAdapter1_GetDesc1(adapter, &desc));
    printf("DXGI: %ls (vendor %04x)\n", desc.Description, desc.VendorId);
    CHECK(D3D12CreateDevice((IUnknown *)adapter, D3D_FEATURE_LEVEL_12_0, &IID_ID3D12Device, (void **)&device));
    puts("D3D12 device created (FL 12_0)");
    D3D12_FEATURE_DATA_D3D12_OPTIONS5 options = {0};
    CHECK(ID3D12Device_CheckFeatureSupport(device, D3D12_FEATURE_D3D12_OPTIONS5, &options, sizeof(options)));
    printf("DXR tier: %u.%u\n", options.RaytracingTier / 10, options.RaytracingTier % 10);
    int result = check_copy(device);
    ID3D12Device_Release(device);
    IDXGIAdapter1_Release(adapter);
    IDXGIFactory1_Release(factory);
    return result;
}
