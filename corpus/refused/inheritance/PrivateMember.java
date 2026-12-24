class Base {
    private int x;
}

public class PrivateMember extends Base {
    int read() {
        return x; // error: NJS0001
    }
}
