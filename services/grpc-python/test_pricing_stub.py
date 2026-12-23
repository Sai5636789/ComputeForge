import math
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from pricing_stub import PriceRequest, PricingStub  # noqa: E402

stub = PricingStub()
REQ = PriceRequest(100, 100, 0.05, 0.20, 1.0, True)


def test_textbook_call_and_put():
    call = stub.price_european(REQ)
    assert abs(call.price - 10.4506) < 1e-3
    assert abs(call.delta - 0.6368) < 1e-3
    put = stub.price_european(PriceRequest(100, 100, 0.05, 0.20, 1.0, False))
    assert abs(put.price - 5.5735) < 1e-3
    # put-call parity
    assert abs((call.price - put.price) - (100 - 100 * math.exp(-0.05))) < 1e-9


def test_monte_carlo_agrees_with_closed_form():
    price, se, paths = stub.monte_carlo_european(REQ, 50_000, seed=42)
    assert paths == 50_000
    assert abs(price - stub.price_european(REQ).price) < 4 * se


def test_proto_contract_declares_services():
    proto = (pathlib.Path(__file__).parents[2]
             / "shared-contracts/grpc/computeforge.proto").read_text()
    for token in ["service PricingService", "service OrderBookService",
                  "rpc PriceEuropean", "rpc MonteCarloEuropean",
                  "rpc SubmitOrder", "rpc CancelOrder"]:
        assert token in proto
