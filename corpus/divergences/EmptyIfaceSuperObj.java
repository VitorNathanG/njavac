interface Empty {
}

public class EmptyIfaceSuperObj implements Empty {
    int hash() {
        return Empty.super.hashCode(); // error: NJS0001
    }
}
