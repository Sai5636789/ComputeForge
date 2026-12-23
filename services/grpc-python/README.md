# gRPC pricing service (contract + reference stub)

`shared-contracts/grpc/computeforge.proto` defines PricingService and
OrderBookService. `pricing_stub.py` is a stdlib-only reference implementation
of the pricing math (same formulas as the C++ quant engine), verified by
`test_pricing_stub.py`. No gRPC server is deployed and grpcio was not
installed in the authoring environment, so generated stubs / a live server
still need: `pip install -r requirements.txt`, protoc generation, and a
thin servicer wrapper.
