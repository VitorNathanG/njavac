interface Limits {
    int MAX = 1;
}

public class AssignInterfaceField {
    void run() {
        Limits.MAX = 2; // error: NJS0001
    }
}
