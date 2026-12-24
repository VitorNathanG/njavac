public class ConstructorCycle {
    ConstructorCycle() {
        this(); // error: NJS0001
    }
}
