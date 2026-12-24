interface Left {
    default void run() {
    }
}

interface Right {
    default void run() {
    }
}

public class ConflictingDefaults implements Left, Right { // error: NJS0001
}
