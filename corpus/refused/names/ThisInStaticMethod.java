public class ThisInStaticMethod {
    static Object self() {
        return this; // error: NJS0001
    }
}
