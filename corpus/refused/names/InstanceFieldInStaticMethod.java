public class InstanceFieldInStaticMethod {
    int x;

    static int read() {
        return x; // error: NJS0001
    }
}
