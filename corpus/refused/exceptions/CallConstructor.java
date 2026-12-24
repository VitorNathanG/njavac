class Resource {
    Resource() throws Exception {
    }
}

public class CallConstructor {
    static Resource run() {
        return new Resource(); // error: NJS0001
    }
}
