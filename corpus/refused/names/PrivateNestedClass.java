class PrivateNestedClass {
    PrivateNeighbor.Hidden hidden; // error: NJS0001
}

class PrivateNeighbor {
    private static class Hidden {
    }
}
