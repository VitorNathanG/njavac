class Source {
    static int read() throws Exception {
        return 1;
    }
}

public interface InterfaceField {
    int VALUE = Source.read(); // error: NJS0001
}
